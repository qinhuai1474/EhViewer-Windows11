//! Port of SXJ `EhEngine`: high-level gallery operations used by Tauri commands.

use super::client;
use super::dns;
use super::data::{GalleryDetail, GalleryInfo, GalleryListResult, OnlinePage, PreviewItem};
use super::err::{EhError, EhResult};
use super::parser::{api, gallery_detail, gallery_list, gallery_page};
use super::tags;
use super::url;

/// Applies site, session cookies, uconfig, proxy, custom host and the hosts
/// override table to the shared HTTP client (mirrors the singleton settings of
/// SXJ). Called at startup and whenever settings change so all network options
/// (DNS / proxy / hosts) take effect immediately.
pub fn apply_settings(s: &crate::settings::Settings) {
    client::set_site(s.site);
    client::apply_cookies(s);
    client::apply_proxy(s.proxy_type, s.proxy_url.clone());
    client::apply_network(
        s.timeout_secs,
        s.use_builtin_hosts,
        if s.doh_url.trim().is_empty() {
            None
        } else {
            Some(s.doh_url.clone())
        },
    );
    url::set_host_override(s.custom_host.clone());
    dns::apply_hosts_text(&s.hosts_override);
    url::set_image_host_allowlist(&s.image_host_allowlist);
    super::cooldown::select_route(s.site);
}

/// Applies the configured thumbnail resolution to an optional URL.
fn apply_thumb(opt: Option<String>) -> Option<String> {
    opt.map(|u| super::thumb::apply(&u))
}

// Capture credits before display translation can remove a tag namespace.
fn credits<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> (String, String) {
    let (mut artist, mut group, mut circle) = ("", "", "");
    for (namespace, value) in tags {
        let value = value.trim();
        if value.is_empty() { continue; }
        match namespace.trim().trim_end_matches(':').trim().to_ascii_lowercase().as_str() {
            "artist" if artist.is_empty() => artist = value,
            "group" if group.is_empty() => group = value,
            "circle" if circle.is_empty() => circle = value,
            _ => {}
        }
    }
    (artist.into(), if group.is_empty() { circle } else { group }.into())
}

#[test]
fn credits_use_only_explicit_namespaces() {
    let list = ["uploader:Poster", "Artist: Creator", "group:Studio", "artist:Other"];
    assert_eq!(credits(list.iter().filter_map(|s| s.split_once(':'))),
        ("Creator".into(), "Studio".into()));
    assert_eq!(credits([("uploader", "Poster"), ("artist:", " ")].into_iter()), Default::default());
    assert_eq!(credits([("circle:", "Team")].into_iter()), ("".into(), "Team".into()));
}

/// Fetches a gallery list page and parses it.
pub async fn get_gallery_list(url: &str, japanese: bool) -> EhResult<GalleryListResult> {
    let site = match url::url_host(url).as_deref() {
        Some("exhentai.org") => url::SITE_EX,
        _ => url::SITE_E,
    };
    ensure_site(site);
    let body = client::get_text(url, None).await?;
    let mut result = gallery_list::parse(&body)?;
    if japanese {
        for batch in result.items.chunks_mut(25) {
            // Metadata is optional. Keep the original list on API failure.
            if fill_japanese_titles(site, batch).await.is_err() {
                break;
            }
        }
    }
    for item in result.items.iter_mut() {
        (item.artist, item.circle) = credits(item.tags.iter().filter_map(|t| t.split_once(':')));
        for tag in item.tags.iter_mut() {
            *tag = tags::translate_list_tag(tag);
        }
        item.thumb = apply_thumb(item.thumb.take());
    }
    url::add_trusted_image_urls(result.items.iter().map(|i| i.thumb.clone()).flatten());
    result.requested_url = Some(url.to_string());
    Ok(result)
}

fn ensure_site(site: u8) {
    if client::site() != site {
        client::set_site(site);
        super::cooldown::select_route(site);
    }
}

/// Fetches a gallery detail page and parses it.
pub async fn get_gallery_detail(
    site: u8,
    gid: u64,
    token: &str,
    index: u32,
) -> EhResult<GalleryDetail> {
    ensure_site(site);
    let u = url::gallery_detail_url(site, gid, token, index, false);
    let body = client::get_text(&u, None).await?;
    let mut detail = gallery_detail::parse(&body)?;
    (detail.artist, detail.circle) = credits(detail.tags.iter().flat_map(|group| {
        group.tags.iter().map(move |tag| (group.name.as_str(), tag.as_str()))
    }));
    for group in detail.tags.iter_mut() {
        let namespace = group.name.clone();
        for tag in group.tags.iter_mut() {
            *tag = tags::translate_detail_tag(&namespace, tag);
        }
    }
    detail.thumb = apply_thumb(detail.thumb.take());
    if let Some(t) = &detail.thumb {
        url::add_trusted_image_urls([t.clone()]);
    }
    Ok(detail)
}

/// Fetches one preview-set page (thumbnails) for a gallery.
pub async fn get_preview_set(
    site: u8,
    gid: u64,
    token: &str,
    index: u32,
) -> EhResult<Vec<PreviewItem>> {
    ensure_site(site);
    let u = url::gallery_detail_url(site, gid, token, index, false);
    let body = client::get_text(&u, None).await?;
    let mut set = gallery_detail::parse_preview_set(&body)?;
    for p in set.iter_mut() {
        p.image_url = super::thumb::apply(&p.image_url);
    }
    url::add_trusted_image_urls(set.iter().map(|p| p.image_url.clone()));
    Ok(set)
}

/// Fetches a single reading/online page. When `p_token` is empty, the correct
/// per-page `/s/` token is resolved from the covering preview set (consistent
/// with the download engine), so a caller can pass `""` and get the right page.
pub async fn get_online_page(
    site: u8,
    gid: u64,
    token: &str,
    index: u32,
    p_token: &str,
) -> EhResult<OnlinePage> {
    get_online_page_with_reload(site, gid, token, index, p_token, None).await
}

pub(crate) async fn get_online_page_with_reload(
    site: u8, gid: u64, token: &str, index: u32, p_token: &str, reload: Option<&str>,
) -> EhResult<OnlinePage> {
    ensure_site(site);
    let p_token = if p_token.is_empty() {
        resolve_online_token(site, gid, token, index).await?
    } else {
        p_token.to_string()
    };
    let mut u = url::gallery_page_url(site, gid, index, &p_token);
    if let Some(key) = reload {
        u.push_str("?nl=");
        u.push_str(key);
    }
    let body = client::get_text(&u, Some(&url::gallery_detail_url(site, gid, token, 0, false))).await?;
    let page = gallery_page::parse(&body, gid, index)?;
    // Trust the reader image host so `fetch_image` can load it even when it is
    // not part of the fixed site family (reader origin is often a tokenized host).
    url::add_trusted_image_urls([page.image_url.clone()]);
    if let Some(o) = &page.origin_image_url {
        url::add_trusted_image_urls([o.clone()]);
    }
    Ok(page)
}

/// Preview page index that covers gallery page `index`. `per_page` is the number
/// of thumbnails per preview set (typically 20).
pub fn preview_page_of(index: u32, per_page: u32) -> u32 {
    if per_page == 0 { 0 } else { index / per_page }
}

/// Finds the per-page `/s/` token for `index` inside a preview set, if present.
pub fn token_for_index(items: &[PreviewItem], index: u32) -> Option<String> {
    items
        .iter()
        .find(|p| p.index == index)
        .and_then(|p| url::page_token_from(&p.page_url))
}

/// Infer preview capacity from the first group, never from a partial last group.
pub async fn resolve_online_token(
    site: u8,
    gid: u64,
    token: &str,
    index: u32,
) -> EhResult<String> {
    let first = get_preview_set(site, gid, token, 0).await?;
    if let Some(t) = token_for_index(&first, index) { return Ok(t); }
    let page = preview_page_of(index, first.len() as u32);
    if page > 0 {
        let items = get_preview_set(site, gid, token, page).await?;
        if let Some(t) = token_for_index(&items, index) { return Ok(t); }
    }
    Err(EhError::Parse(format!("无法解析第 {index} 页的 p_token")))
}


async fn fill_japanese_titles(site: u8, batch: &mut [GalleryInfo]) -> EhResult<()> {
    let pairs: Vec<_> = batch.iter().map(|g| (g.gid, &g.token)).collect();
    let body = client::post_json(
        &url::api_url(site),
        &serde_json::json!({ "method": "gdata", "gidlist": pairs, "namespace": 1 }),
    ).await?;
    api::merge_japanese_titles(batch, &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_page_of_floors_index() {
        assert_eq!(preview_page_of(0, 20), 0);
        assert_eq!(preview_page_of(19, 20), 0);
        assert_eq!(preview_page_of(20, 20), 1);
        assert_eq!(preview_page_of(21, 20), 1);
        assert_eq!(preview_page_of(5, 0), 0);
    }

    #[test]
    fn token_for_index_finds_matching_item() {
        let items = vec![
            PreviewItem { index: 0, image_url: "".into(), page_url: "https://e-hentai.org/s/aaaaaaaaaa/12345-1".into(), width: None, height: None, x_offset: None, y_offset: None, clip_width: None, clip_height: None },
            PreviewItem { index: 1, image_url: "".into(), page_url: "https://e-hentai.org/s/bbbbbbbbbb/12345-2".into(), width: None, height: None, x_offset: None, y_offset: None, clip_width: None, clip_height: None },
        ];
        assert_eq!(token_for_index(&items, 0), Some("aaaaaaaaaa".into()));
        assert_eq!(token_for_index(&items, 1), Some("bbbbbbbbbb".into()));
        assert_eq!(token_for_index(&items, 2), None);
    }
}

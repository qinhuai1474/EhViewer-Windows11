//! Optional Japanese titles for gallery lists. Ignore unrelated metadata.
use super::super::data::GalleryInfo;
use super::super::err::{EhError, EhResult};
use serde::Deserialize;

#[derive(Deserialize)]
struct Response {
    gmetadata: Vec<Title>,
}

#[derive(Deserialize)]
struct Title {
    gid: u64,
    token: Option<String>,
    title_jpn: Option<String>,
}

pub(crate) fn merge_japanese_titles(items: &mut [GalleryInfo], json: &str) -> EhResult<()> {
    let response: Response =
        serde_json::from_str(json).map_err(|e| EhError::Parse(format!("gdata JSON: {e}")))?;
    for row in response.gmetadata {
        let Some(title) = row.title_jpn.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        if let Some(item) = items
            .iter_mut()
            .find(|g| g.gid == row.gid && Some(g.token.as_str()) == row.token.as_deref())
        {
            item.title_jpn = Some(title);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_titles_join_by_identity_and_keep_originals() {
        let mut rows = [
            GalleryInfo {
                gid: 1,
                token: "a".into(),
                title: "Original".into(),
                ..Default::default()
            },
            GalleryInfo {
                gid: 2,
                token: "b".into(),
                ..Default::default()
            },
        ];
        merge_japanese_titles(
            &mut rows,
            r#"{"gmetadata":[
            {"gid":2,"token":"b","title_jpn":" "},
            {"gid":2,"token":"wrong","title_jpn":"wrong"},
            {"gid":3,"error":"unavailable"},
            {"gid":1,"token":"a","title_jpn":"日本語","rating":4.5,"tags":null}
        ]}"#,
        )
        .unwrap();
        assert_eq!(rows[0].title, "Original");
        assert_eq!(
            serde_json::to_value(&rows[0]).unwrap()["titleJpn"],
            "日本語"
        );
        assert!(rows[1].title_jpn.is_none());
    }

    #[test]
    fn invalid_response_leaves_list_unchanged() {
        let mut rows = [GalleryInfo {
            title: "Original".into(),
            ..Default::default()
        }];
        assert!(merge_japanese_titles(&mut rows, "{}").is_err());
        assert_eq!(rows[0].title, "Original");
        assert!(rows[0].title_jpn.is_none());
    }
}

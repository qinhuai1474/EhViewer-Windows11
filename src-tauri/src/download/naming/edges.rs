//! Bare metadata is ambiguous. Only specific library entries have edge semantics.
use super::{rules, Filter, RenameSkip};
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

const SEP: &str = r"(?:[\s_]*[|丨,，、]+[\s_]*|[\s_]+(?:[-–—]+\s+)?)";
const AI: &str = r"ai[\s_-]*(?:生成|generated)";
static START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(&format!(r"(?i)^(pixiv|接稿中|{AI}){SEP}")).unwrap());
static END: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"(?i){SEP}(animated-webp|animated|webp|uncensored|接稿中|简中|簡中|繁中|{AI})$"
    ))
    .unwrap()
});

// A numeric collision suffix is not part of a version label. Never discard it.
static DATED_VERSION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
    r"(?i)^((?:19|20)[0-9]{2} (?:0?[1-9]|1[0-2]) (?:0?[1-9]|[12][0-9]|3[01])) uncensored( [1-9][0-9]{0,2})$"
).unwrap()
});

impl Filter {
    fn edge_enabled(&self, raw: &str) -> bool {
        let folded = rules::fold(raw);
        let key = folded.replace(|c: char| c.is_whitespace() || matches!(c, '_' | '-'), "");
        if key == "animatedwebp" {
            return self.terms.contains("animated") && self.terms.contains("webp");
        }
        let tag = match key.as_str() {
            "aigenerated" => "ai generated",
            _ => key.as_str(),
        };
        self.terms.contains(tag)
    }

    pub(super) fn strip_edges<'a>(&self, cleaned: &'a str) -> Result<Cow<'a, str>, RenameSkip> {
        let mut text = cleaned.trim();
        loop {
            let before = text;
            if let Some(m) = START.captures(text) {
                if self.edge_enabled(&m[1]) {
                    text = text[m.get(0).unwrap().end()..].trim_start();
                }
            }
            if let Some(m) = END.captures(text) {
                if self.edge_enabled(&m[1]) {
                    text = text[..m.get(0).unwrap().start()].trim_end();
                }
            }
            if text == before {
                break;
            }
        }
        if text != cleaned.trim()
            && (self.edge_enabled(text) || !text.chars().any(char::is_alphanumeric))
        {
            return Err(RenameSkip::EmptyTitle);
        }
        if self.terms.contains("uncensored") {
            if let Some(m) = DATED_VERSION.captures(text) {
                return Ok(Cow::Owned(format!("{}{}", &m[1], &m[2])));
            }
        }
        Ok(Cow::Borrowed(text))
    }
}

#[cfg(test)]
mod tests {
    use super::super::default_filter_terms;
    use super::*;

    #[test]
    fn removes_enabled_edges_without_matching_interior_words() {
        let mut terms = default_filter_terms();
        terms.push("uncensored".into());
        let f = Filter::new(&terms);
        for (src, want) in [
            ("PiXiV Book Animated WebP", "Book"),
            ("接稿中 作品 AI 生成", "作品"),
            ("Pixiv_作品_AI-Generated", "作品"),
            ("作品 - Animated WEBP", "作品"),
            ("作品 簡中", "作品"),
            ("作品  接稿中", "作品"),
            ("[Animated WebP] Book [120P]", "Book"),
            ("[接稿中] Book", "Book"),
            ("[AI 生成] Book", "Book"),
            ("Pixiv | Book | Animated-WebP", "Book"),
            ("AI Generated Book 第3卷 2019-2024", "Book 第3卷 2019-2024"),
            ("2024 01 31 Uncensored 1", "2024 01 31 1"),
            ("2024 01 31 Uncensored", "2024 01 31"),
            ("Volume 1 Animated", "Volume 1"),
            ("Book Animated Edition", "Book Animated Edition"),
            ("Book Pixiv Story", "Book Pixiv Story"),
            ("Uncensored Love", "Uncensored Love"),
            ("Animated Life", "Animated Life"),
            ("Ai Hoshino", "Ai Hoshino"),
            ("AI", "AI"),
            ("Pixivision", "Pixivision"),
            ("MyWebP", "MyWebP"),
            ("接稿中的日子", "接稿中的日子"),
            ("[A] Pixiv Book 第2卷 Animated WebP", "Book 第2卷"),
            (
                "Pixiv 合集 2019.01-2024.12 Vol. 12 AI 生成",
                "合集 2019.01-2024.12 Vol. 12",
            ),
            ("作品 [第3话] [2020-2025] WebP", "作品 第3话 2020-2025"),
        ] {
            let expected = format!("[A] {want}");
            assert_eq!(f.plan(src, Some("A"), None).unwrap(), expected, "{src}");
            assert_eq!(
                f.plan(&expected, Some("A"), None).unwrap(),
                expected,
                "{src}"
            );
        }
    }

    #[test]
    fn credits_empty_titles_and_disabled_tags_are_safe() {
        let f = Filter::new(&default_filter_terms());
        for artist in ["Animated", "AI", "Pixiv", "WebP", "接稿中"] {
            let src = format!("[{artist}] Book Animated WebP");
            assert_eq!(
                f.plan(&src, Some(artist), None).unwrap(),
                format!("[{artist}] Book")
            );
        }
        for src in [
            "Pixiv Animated WebP",
            "接稿中 [120P] Animated",
            "Pixiv AI 生成",
        ] {
            assert_eq!(f.plan(src, Some("A"), None), Err(RenameSkip::EmptyTitle));
        }
        assert_eq!(
            f.plan("Book Uncensored", None, None).unwrap(),
            "Book Uncensored"
        );
        let off = Filter::new(&[]);
        assert_eq!(
            off.plan("Pixiv Book Animated WebP", None, None).unwrap(),
            "Pixiv Book Animated WebP"
        );
    }
}

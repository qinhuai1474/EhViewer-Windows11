//! Gallery folder renaming pipeline: `<gid>-<sanitized title>` -> `[Author] Title` or `Title`.
//!
//! Queued galleries use the stored title plus metadata captured at download time
//! (`artist`, `group`, `language`). Off-queue folders fall back to the title from
//! their own `gid-<title>` basename. A configurable blocklist strips useless tags
//! (language / translator / AI / Patreon / Pixiv / Unifans...) and letters remain
//! as the work name. Author resolution: favorite tag -> metadata
//! verified `artist` tag -> `group` / `circle` tag. Never use the uploader.

use std::fmt;
mod rules;
mod edges;

/// A rename that cannot be produced (the gallery is left untouched).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameSkip {
    /// After tag filtering the work title became empty.
    EmptyTitle,
}

impl fmt::Display for RenameSkip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RenameSkip::EmptyTitle => write!(f, "作品名为空"),
        }
    }
}

/// One renamed (or skipped / failed) gallery entry, returned to the UI for both
/// the preview and the execution report.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameEntry {
    pub gid: u64,
    /// Pre-rename folder basename, e.g. `1234567-My Gallery_ Volume 1`.
    pub old_name: String,
    /// Post-rename folder basename, e.g. `[Author Name] My Gallery Volume 1`.
    pub new_name: String,
    pub collision: u64,
    /// `renamed` | `skipped` | `failed`.
    pub status: String,
    /// Human-readable reason for skipped / failed entries.
    pub reason: Option<String>,
}

/// Aggregate result of a preview or an execution run.
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenameReport {
    pub entries: Vec<RenameEntry>,
    pub renamed: usize,
    pub skipped: usize,
    pub failed: usize,
}

/// Default blocklist of useless title tags. Users may override it through the
/// `rename_filter_terms` setting; an empty list falls back to this one.
#[derive(serde::Deserialize)]
struct Group {
    terms: Vec<String>,
    #[cfg(test)]
    #[serde(default)]
    optional: Vec<String>,
}
static GROUPS: std::sync::LazyLock<Vec<Group>> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/renameTerms.json")))
        .expect("valid built-in rename terms")
});

pub fn default_filter_terms() -> Vec<String> {
    GROUPS
        .iter()
        .flat_map(|group| group.terms.iter().cloned())
        .collect()
}

/// Parses the gallery folder basename `<gid>-<the rest>` back into `(gid, rest)`.
/// Only an all-digit 6-9 char prefix (matches SXJ `\d{7,8}` gids) is accepted.
pub fn parse_old_folder_name(name: &str) -> Option<(u64, &str)> {
    let dash = name.find('-')?;
    let prefix = &name[..dash];
    if prefix.is_empty()
        || !(6..=9).contains(&prefix.len())
        || !prefix.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let gid: u64 = prefix.parse().ok()?;
    if gid == 0 {
        return None;
    }
    Some((gid, &name[dash + 1..]))
}

/// Computes the new folder name `[Author] Title`, or the reason it cannot be
/// produced. `title` is the raw stored gallery title (brackets intact).
pub fn plan_rename(
    title: &str,
    artist: Option<&str>,
    language: Option<&str>,
    terms: &[String],
) -> Result<String, RenameSkip> {
    Filter::new(terms).plan(title, artist, language)
}

const PREFIX: &str = "regex:";

fn custom_rules(terms: &[String]) -> Result<Vec<regex::Regex>, String> {
    let mut rules = Vec::new();
    for pattern in terms.iter().filter_map(|s| s.strip_prefix(PREFIX)) {
        if rules.len() >= 32 || pattern.len() > 2048 {
            return Err("最多 32 条自定义正则，每条最多 2048 字节".into());
        }
        // Validate the standalone syntax before adding anchors. This prevents
        // unmatched parentheses escaping the wrapper without compiling twice.
        regex_syntax::ast::parse::Parser::new()
            .parse(pattern)
            .map_err(|_| "正则无效或过于复杂，请检查 Rust 正则语法")?;
        let re = regex::RegexBuilder::new(&format!(r"\A(?:{pattern})\z"))
            .size_limit(1024 * 1024)
            .dfa_size_limit(256 * 1024)
            .build()
            .map_err(|_| "正则无效或过于复杂，请检查 Rust 正则语法")?;
        if pattern.trim().is_empty() || re.is_match("") {
            return Err("正则不能匹配空字符串".into());
        }
        rules.push(re);
    }
    Ok(rules)
}

pub(crate) fn validate_terms(terms: &[String]) -> Result<(), String> {
    custom_rules(terms).map(|_| ())
}

pub(crate) fn validate_authors(entries: Vec<String>) -> Result<Vec<String>, String> {
    let mut keys = std::collections::HashSet::new();
    let mut names = Vec::new();
    for entry in entries {
        let name = entry.trim();
        if name.encode_utf16().count() > 128
            || !name.chars().any(char::is_alphanumeric)
            || name
                .chars()
                .any(|c| c.is_control() || r#"<>:"/\|?*[]【】［］"#.contains(c))
        {
            return Err("请输入有效的作者名，不含外层括号或文件名禁用字符".into());
        }
        // Existing entries come first; keep their original spelling and spacing.
        if keys.insert(rules::fold(name)) {
            names.push(name.to_owned());
        }
    }
    Ok(names)
}

struct Favorite {
    name: String,
    pattern: regex::Regex,
}

pub(super) struct Filter {
    favorites: Vec<Favorite>,
    custom: Vec<regex::Regex>,
    enabled: std::collections::HashSet<String>,
    terms: std::collections::HashSet<String>,
}

fn normalized(input: &str) -> String {
    input
        .chars()
        .map(|c| match c {
            '×' => 'x',
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            _ => c,
        })
        .collect::<String>()
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

impl Filter {
    pub(super) fn new(terms: &[String]) -> Self {
        Self {
            favorites: Vec::new(),
            enabled: terms
                .iter()
                .filter(|t| rules::is_rule(t))
                .cloned()
                .collect(),
            custom: custom_rules(terms).unwrap_or_default(),
            terms: terms
                .iter()
                .filter(|t| {
                    !t.starts_with(PREFIX) && t.as_str() != "regex-off:" && !rules::is_rule(t)
                })
                .map(|t| normalized(t))
                .filter(|t| !t.is_empty())
                .collect(),
        }
    }

    pub(super) fn with_authors(mut self, names: &[String]) -> Self {
        self.favorites = names
            .iter()
            .filter_map(|name| {
                let name = validate_authors(vec![name.clone()]).ok()?.pop()?;
                let pattern = regex::RegexBuilder::new(&regex::escape(&name))
                    .case_insensitive(true)
                    .build()
                    .ok()?;
                Some(Favorite { name, pattern })
            })
            .collect();
        self.favorites
            .sort_by_key(|f| std::cmp::Reverse(f.name.chars().count()));
        self
    }

    fn favorite<'a>(
        &'a self,
        title: &str,
        artist: Option<&str>,
        circle: Option<&str>,
    ) -> Option<(&'a str, String)> {
        for fav in &self.favorites {
            for m in fav.pattern.find_iter(title) {
                let before = &title[..m.start()];
                let after = &title[m.end()..];
                if before
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric)
                    || after.chars().next().is_some_and(char::is_alphanumeric)
                {
                    continue;
                }
                let rest = match (
                    before.trim_end().chars().next_back(),
                    after.trim_start().chars().next(),
                ) {
                    (Some('['), Some(']'))
                    | (Some('【'), Some('】'))
                    | (Some('［'), Some('］'))
                    | (Some('('), Some(')'))
                    | (Some('（'), Some('）')) => {
                        let mut head = before.trim_end().chars();
                        head.next_back();
                        let mut tail = after.trim_start().chars();
                        tail.next();
                        format!("{} {}", head.as_str(), tail.as_str())
                    }
                    _ => format!("{before} {after}"),
                };
                return Some((&fav.name, rest.trim_matches([' ', '-', '_']).to_owned()));
            }
        }
        if self.favorites.is_empty() {
            return None;
        }
        for credit in [artist, circle].into_iter().flatten() {
            if let Some(fav) = self
                .favorites
                .iter()
                .find(|f| rules::fold(&f.name) == rules::fold(credit))
            {
                return Some((&fav.name, title.to_owned()));
            }
        }
        None
    }

    fn literal(&self, inner: &str, language: Option<&str>) -> bool {
        let key = normalized(inner);
        if key.is_empty()
            || self.terms.contains(&key)
            || (key == "ai 生成" && self.terms.contains("ai生成"))
            || language.is_some_and(|l| normalized(l) == key)
        {
            return true;
        }

        // Match whole metadata groups only. A plain author like "Digital Garden"
        // or "Ai Hoshino" must not be removed by one matching word.
        key.contains(' ') && key.split_whitespace().all(|word| self.terms.contains(word))
    }

    pub(super) fn plan(
        &self,
        title: &str,
        artist: Option<&str>,
        language: Option<&str>,
    ) -> Result<String, RenameSkip> {
        self.plan_with_circle(title, artist, None, language)
    }

    // A previous rename may have retained an author no longer present in the queue.
    pub(super) fn existing_credit<'a>(&self, name: &'a str) -> Option<&'a str> {
        let (credit, rest) = name.strip_prefix('[')?.split_once("] ")?;
        if credit.trim().is_empty() || rest.trim().is_empty() { return None; }
        self.classify_title(credit, None).map(|_| credit)
    }

    pub(super) fn plan_with_circle(
        &self,
        title: &str,
        artist: Option<&str>,
        circle: Option<&str>,
        language: Option<&str>,
    ) -> Result<String, RenameSkip> {
        let matched = self.favorite(title, artist, circle);
        let (title, artist) = match &matched {
            Some((name, remainder)) => (remainder.as_str(), Some(*name)),
            None => (title, artist.or(circle)),
        };
        let mut rest = title.trim_start();
        let mut cleaned = String::new();
        // Remove a repeated credit, but never promote arbitrary brackets to author.
        let mut credit_removed = false;
        while !rest.is_empty() {
            if let Some((inner, tail, square)) = group(rest) {
                if square
                    && !credit_removed
                    && artist.is_some_and(|a| rules::fold(a) == rules::fold(inner))
                {
                    credit_removed = true;
                    rest = tail;
                    continue;
                }
                cleaned.push(' ');
                if let Some(value) = self.classify_title(inner, language) {
                    // Preserve the boundary of retained groups until edge matching ends.
                    cleaned.push('[');
                    cleaned.push_str(&value);
                    cleaned.push_str("] ");
                }
                rest = tail;
            } else {
                let ch = rest.chars().next().unwrap();
                cleaned.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
        let cleaned = to_folder_name(&self.strip_edges(&cleaned)?);
        let title = cleaned.trim_end_matches(['.', ' ']);
        if title.is_empty() {
            return Err(RenameSkip::EmptyTitle);
        }
        let author = matched
            .as_ref()
            .map(|(name, _)| name.to_string())
            .unwrap_or_else(|| artist.map(to_folder_name).unwrap_or_default());
        if !author.is_empty() {
            return Ok(format!("[{author}] {title}"));
        }
        // A bare title can be a Windows device name, even with an extension.
        if reserved_device(&title.to_uppercase()) {
            return Ok(format!("_{title}"));
        }
        Ok(title.to_owned())
    }
}

pub(crate) fn reserved_device(uppercase_name: &str) -> bool {
    let base = uppercase_name.split('.').next().unwrap_or("").trim_end();
    matches!(base, "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
        || ["COM", "LPT"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
        })
}

fn group(input: &str) -> Option<(&str, &str, bool)> {
    let open = input.chars().next()?;
    let (close, square) = match open {
        '[' => (']', true),
        '【' => ('】', true),
        '［' => ('］', true),
        '(' => (')', false),
        '（' => ('）', false),
        _ => return None,
    };
    let (inner, tail) = input[open.len_utf8()..].split_once(close)?;
    Some((inner, tail, square))
}

/// Sanitizes a name for use as a folder basename: keeps alphanumerics (incl.
/// CJK), `- . space`, replaces every other character with `_`, then converts the
/// leftover underscores to spaces and collapses runs of spaces.
fn to_folder_name(name: &str) -> String {
    let mut buf = String::with_capacity(name.len());
    for c in name.chars() {
        if matches!(c, '～' | '〜' | '~' | '–' | '—') {
            buf.push('-');
        } else if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') {
            buf.push(c);
        } else {
            buf.push('_');
        }
    }
    buf.replace('_', " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r<'a>(
        title: &str,
        artist: Option<&str>,
        language: Option<&str>,
    ) -> Result<String, RenameSkip> {
        plan_rename(title, artist, language, &default_filter_terms())
    }

    #[test]
    fn gid_parsing() {
        assert_eq!(
            parse_old_folder_name("1234567-Title").map(|(g, _)| g),
            Some(1234567)
        );
        assert_eq!(
            parse_old_folder_name("12345678-Hi").map(|(g, _)| g),
            Some(12345678)
        );
        assert!(parse_old_folder_name("Default").is_none());
        assert!(
            parse_old_folder_name("12-X").is_none(),
            "too-short gid is ignored"
        );
        assert!(parse_old_folder_name("").is_none());
        assert!(parse_old_folder_name("1234567-Dir/Sub")
            .map(|(g, _)| g)
            .is_some());
    }

    #[test]
    fn author_priority() {
        // An unverified leading bracket cannot override explicit metadata.
        assert_eq!(
            r("[Yom] Shopping Day", Some("fakeartist"), None).unwrap(),
            "[fakeartist] Yom Shopping Day"
        );
        // No bracket -> metadata artist.
        assert_eq!(
            r("Shopping Day", Some("Hoshizora Sora"), None).unwrap(),
            "[Hoshizora Sora] Shopping Day"
        );
        assert_eq!(r("Shopping Day", None, None).unwrap(), "Shopping Day");
    }

    #[test]
    fn uncredited_titles_use_the_same_filters_without_a_placeholder() {
        for (input, expected) in [
            ("[Chinese] 作品 [120P] (Digital)", "作品"),
            (
                "作品 [第2卷] [2020-2024] [全彩版] [1.5GB]",
                "作品 第2卷 2020-2024 全彩版",
            ),
            ("(C104) Book [English] [4K]", "Book"),
            ("Nul.txt [120P]", "_Nul.txt"),
        ] {
            assert_eq!(r(input, None, None).unwrap(), expected);
        }
        assert_eq!(r("Book", Some("???"), None).unwrap(), "Book");
        assert_eq!(
            r("[Chinese] [120P]", None, None),
            Err(RenameSkip::EmptyTitle)
        );
        assert_eq!(r("..", None, None), Err(RenameSkip::EmptyTitle));
        assert_eq!(
            plan_rename(
                "Book [sample123]",
                None,
                None,
                &["regex:sample[0-9]+".into()]
            )
            .unwrap(),
            "Book"
        );
    }

    #[test]
    fn leading_language_bracket_is_not_author() {
        // `[Chinese] Title` has no real author; metadata supplies it.
        let name = r("[Chinese] First Love", Some("Yom"), None).unwrap();
        assert_eq!(name, "[Yom] First Love");
    }

    #[test]
    fn strips_useless_tags() {
        assert_eq!(
            r(
                "[Yom] Title [Chinese] [AI Generated] [Patreon]",
                Some("Yom"),
                None
            )
            .unwrap(),
            "[Yom] Title"
        );
        assert_eq!(
            r("Title (CHN) [translated]", Some("Foo"), None).unwrap(),
            "[Foo] Title"
        );
        assert_eq!(
            r("Title [English] [DL版]", Some("Anonymous"), None).unwrap(),
            "[Anonymous] Title"
        );
    }

    #[test]
    fn language_metadata_removes_matching_bracket() {
        assert_eq!(
            r("Koi [Chinese] Extra", Some("Foo"), Some("chinese")).unwrap(),
            "[Foo] Koi Extra"
        );
        // A stray non-language bracket is preserved (decorative parentheses too).
        assert_eq!(
            r("[Foo] Title [Series Name]", Some("Foo"), None).unwrap(),
            "[Foo] Title Series Name"
        );
    }

    #[test]
    fn underscore_becomes_space() {
        assert_eq!(
            r("[Foo] My_Series_ /_v1_", Some("Foo"), None).unwrap(),
            "[Foo] My Series v1"
        );
    }

    #[test]
    fn idempotent() {
        let first = r("[Yom] Shopping Day", Some("Yom"), None).unwrap();
        let second = r("[Yom] Shopping Day", Some("Yom"), None).unwrap();
        assert_eq!(first, second);
        assert_eq!(first, "[Yom] Shopping Day");
    }

    #[test]
    fn empty_title_after_filter_skips() {
        assert_eq!(
            r("[Chinese] [AI Generated]", Some("Foo"), None),
            Err(RenameSkip::EmptyTitle)
        );
    }

    #[test]
    fn custom_terms_work() {
        let custom = vec!["mycustomtag".to_string()];
        let name = plan_rename("[Foo] Title [MyCustomTag]", Some("Foo"), None, &custom).unwrap();
        assert_eq!(name, "[Foo] Title");
        // Default terms do not know it, so the tag is kept.
        let name2 = plan_rename(
            "[Foo] Title [MyCustomTag]",
            Some("Foo"),
            None,
            &default_filter_terms(),
        )
        .unwrap();
        assert_eq!(name2, "[Foo] Title MyCustomTag");
    }

    #[test]
    fn metadata_before_author_and_multibyte_brackets() {
        assert_eq!(
            r(
                "(C104)【某某漢化組】［作者］作品（電子版）【簡體中文】",
                Some("作者"),
                None
            )
            .unwrap(),
            "[作者] 作品"
        );
        assert_eq!(
            r(
                "[中文][Artist] Book [Pixiv ID: 123456] [1920×1080] [AI-Generated]",
                Some("Artist"),
                None
            )
            .unwrap(),
            "[Artist] Book"
        );
        assert_eq!(
            r(
                "[作者] 作品 [DLsite RJ123456] [Translated by Test] [繁中]",
                Some("作者"),
                None
            )
            .unwrap(),
            "[作者] 作品"
        );
    }

    #[test]
    fn names_and_numbers_survive() {
        assert_eq!(
            r(
                "[Ai Hoshino] Digital [Vol. 2] (2024) [Series Name]",
                Some("Ai Hoshino"),
                None
            )
            .unwrap(),
            "[Ai Hoshino] Digital Vol. 2 2024 Series Name"
        );
        assert_eq!(
            r(
                "[Digital Garden] No Text [English Rose]",
                Some("Digital Garden"),
                None
            )
            .unwrap(),
            "[Digital Garden] No Text English Rose"
        );
        assert_eq!(
            r("[作者] 第1话[汉化组]下篇", Some("作者"), None).unwrap(),
            "[作者] 第1话 下篇"
        );
    }

    #[test]
    fn custom_phrases_and_opt_out() {
        let terms = vec!["my tag".to_owned()];
        assert_eq!(
            plan_rename(
                "[Author] Book [MY-TAG] [4K] [English]",
                Some("Author"),
                None,
                &terms
            )
            .unwrap(),
            "[Author] Book 4K English"
        );
    }

    #[test]
    fn specs_and_mixed_groups() {
        for tag in [
            "1P",
            "05P",
            "共128页",
            "合計 28枚",
            "Pages: 124",
            "10000P",
            "24ページ",
            "120P+30P",
            "120P+3V/1.5GB",
            "120P-1.2GB",
            "120P PNG",
            "Chinese / Digital / 120P",
            "120P 3840×2160",
            "300 DPI",
            "24張",
            "３５０ＭＢ",
        ] {
            assert_eq!(
                r(&format!("[作者] 作品 [{tag}]"), Some("作者"), None).unwrap(),
                "[作者] 作品",
                "{tag}"
            );
        }
    }

    #[test]
    fn calendar_validation_and_protected_ranges() {
        for tag in [
            "更新至2024年2月29日",
            "20250115 Updated",
            "2025-01-15 18:30:45",
            "Last Update: 2025.01.15",
            "2025/1/5更新",
        ] {
            assert_eq!(
                r(&format!("[A] Book [{tag}]"), Some("A"), None).unwrap(),
                "[A] Book",
                "{tag}"
            );
        }
        for tag in [
            "2025-02-29更新",
            "2025-02-31更新",
            "2024-01-01",
            "202401",
            "2024年上半年",
            "2024 Q1",
            "2020-2025",
            "202401-202412",
            "2023.01-2024.12",
            "2023年1月-2024年12月",
            "2025-01-15 25.00",
        ] {
            assert_eq!(
                r(&format!("[A] Book [{tag}]"), Some("A"), None).unwrap(),
                format!("[A] Book {tag}"),
                "{tag}"
            );
        }
        assert_eq!(
            r("[A] Book [Fanbox 2025-01 350P]", Some("A"), None).unwrap(),
            "[A] Book 2025-01"
        );
    }

    #[test]
    fn preserve_authors_names_and_volumes() {
        for tag in [
            "第120页",
            "第120话",
            "Vol.120",
            "Part 120",
            "1-120",
            "120",
            "120P-150P",
            "合集",
            "総集編",
            "完整版",
            "Series 2",
            "The Digital World",
            "No Text Club",
            "120P Book",
        ] {
            assert_eq!(
                r(
                    &format!("[Ai Hoshino] Book [{tag}]"),
                    Some("Ai Hoshino"),
                    None
                )
                .unwrap(),
                format!("[Ai Hoshino] Book {tag}"),
                "{tag}"
            );
        }
        assert_eq!(
            r("[AI] Novel [24P]", Some("AI"), None).unwrap(),
            "[AI] Novel"
        );
        assert_eq!(
            r("[A] 作品 120P 2024年合集", Some("A"), None).unwrap(),
            "[A] 作品 120P 2024年合集"
        );
    }

    #[test]
    fn categories_and_dynamic_rules() {
        let terms = default_filter_terms();
        assert_eq!(
            terms.iter().collect::<std::collections::HashSet<_>>().len(),
            terms.len()
        );
        for tag in [
            "COMITIA150",
            "COMIC1☆23",
            "例大祭22",
            "RJ01234567",
            "Pixiv UID: 12345678",
            "某某汉化工作室",
            "某某汉化组出品",
            "Edited by Sample",
            "QQ群:12345678",
            "https://example.org/a",
        ] {
            assert_eq!(
                r(&format!("({tag}) [A] Book"), Some("A"), None).unwrap(),
                "[A] Book",
                "{tag}"
            );
        }
    }

    #[test]
    fn custom_regex_matches_complete_groups_only() {
        let terms = vec![r"regex:ABC \d{1,3}|Sample".to_string()];
        let result = plan_rename(
            "[Sample] Sample [ABC 123] [abc 123] [My Sample] (Sample)",
            Some("Sample"),
            None,
            &terms,
        )
        .unwrap();
        assert_eq!(result, "[Sample] Sample abc 123 My Sample");
        assert_eq!(
            plan_rename("[A] Title [ABC 1]", Some("A"), None, &[]).unwrap(),
            "[A] Title ABC 1"
        );
    }

    #[test]
    fn broad_regex_respects_protected_groups() {
        assert_eq!(
            plan_rename(
                "[Artist] Title [Vol.2] [第3卷] [2020-2024] [合集] [Noise]",
                Some("Artist"),
                None,
                &["regex:.+".into()]
            )
            .unwrap(),
            "[Artist] Title Vol.2 第3卷 2020-2024 合集"
        );
    }

    #[test]
    fn reject_invalid_custom_rules() {
        for rule in ["regex:(", "regex:.*", "regex:", "regex:a)|(?:b"] {
            assert!(super::validate_terms(&[rule.into()]).is_err());
        }
        assert!(super::validate_terms(&vec!["regex:a".into(); 33]).is_err());
    }

    #[test]
    fn built_in_rule_can_be_removed() {
        for (term, tag) in [("页数与张数", "42P"), ("分辨率", "4K"), ("comiket", "C100")] {
            let input = format!("[A] Title [{tag}]");
            assert_eq!(
                plan_rename(&input, Some("A"), None, &[term.into()]).unwrap(),
                "[A] Title"
            );
            assert_eq!(
                plan_rename(&input, Some("A"), None, &[]).unwrap(),
                format!("[A] Title {tag}")
            );
        }
    }

    #[test]
    fn version_tags_preserved_until_enabled() {
        for tag in GROUPS.iter().flat_map(|g| &g.optional) {
            let input = format!("[{tag}] [作者] 作品");
            assert_eq!(
                r(&input, Some("作者"), None).unwrap(),
                format!("[作者] {tag} 作品")
            );
            assert_eq!(
                plan_rename(&input, Some("作者"), None, std::slice::from_ref(tag)).unwrap(),
                "[作者] 作品"
            );
        }
    }

    #[test]
    fn no_broad_credit_or_rule_label_removal() {
        for tag in [
            "作品名称 汉化版",
            "作者名称 汉化",
            "My Translation",
            "广告链接",
            "平台编号",
            "分辨率",
            "修正版",
            "个人整理",
        ] {
            assert_eq!(
                r(&format!("[作者] 作品 [{tag}]"), Some("作者"), None).unwrap(),
                format!("[作者] 作品 {tag}")
            );
        }
        assert_eq!(
            r("[AI] Novel [24P]", Some("AI"), None).unwrap(),
            "[AI] Novel"
        );
    }

    #[test]
    fn consolidated_rules_and_opt_out() {
        for tag in [
            "中文翻譯",
            "汉化组",
            "漢化版",
            "机翻润色",
            "機翻版",
            "嵌字版",
            "machine translation",
            "AI Translated",
            "scanlated",
            "Pixiv ID: 12345",
            "Fantia 1234",
            "DLsite RJ123456",
            "zh cn",
        ] {
            assert_eq!(
                r(&format!("[A] Book [{tag}]"), Some("A"), None).unwrap(),
                "[A] Book",
                "{tag}"
            );
        }
        let mut terms = default_filter_terms();
        terms.retain(|v| v != "页数与张数" && v != "平台编号");
        assert_eq!(
            plan_rename(
                "[A] B [120P] [1080P] [4K] [Pixiv 12345] [Pixiv]",
                Some("A"),
                None,
                &terms
            )
            .unwrap(),
            "[A] B 120P 1080P Pixiv 12345"
        );
    }

    #[test]
    fn no_credit_filters_brackets_without_inventing_an_author() {
        assert_eq!(
            r("[Unknown] Book [120P]", None, None).unwrap(),
            "Unknown Book"
        );
        assert_eq!(r("[Book]", None, None).unwrap(), "Book");
        assert_eq!(r("[AI] Novel [24P]", None, None).unwrap(), "Novel");
    }

    #[test]
    fn favorites_override_metadata_without_substring_matches() {
        let f = Filter::new(&default_filter_terms()).with_authors(&[
            "Sample".into(),
            "Sample Art".into(),
            "A+B".into(),
        ]);
        for (input, expected) in [
            ("[sample] Book [120P]", "[Sample] Book"),
            ("SAMPLE_Book [Vol. 2]", "[Sample] Book Vol. 2"),
            (
                "Book (sample art) [2020-2024]",
                "[Sample Art] Book 2020-2024",
            ),
            ("[A+B] Book", "[A+B] Book"),
            ("Sample2 Book", "[Other] Sample2 Book"),
            ("MySample Book", "[Other] MySample Book"),
        ] {
            assert_eq!(f.plan(input, Some("Other"), None).unwrap(), expected);
        }
        assert_eq!(
            f.plan_with_circle("Book", Some("Other"), Some("sample"), None)
                .unwrap(),
            "[Sample] Book"
        );
        assert_eq!(f.plan("Book [120P]", None, None).unwrap(), "Book");
        assert_eq!(f.plan("Book", Some("Other"), None).unwrap(), "[Other] Book");
    }
}

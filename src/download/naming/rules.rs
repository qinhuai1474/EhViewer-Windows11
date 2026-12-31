use super::Filter;
use regex::Regex;
use std::sync::LazyLock;

static LIBRARY: LazyLock<std::collections::BTreeMap<String, Vec<String>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/assets/renameRules.json"))).unwrap()
});

pub(super) fn is_rule(key: &str) -> bool {
    LIBRARY.contains_key(key)
}

// Only these rules need calendar, numeric or compound-group checks.
static SIMPLE: LazyLock<Vec<(&str, Regex)>> = LazyLock::new(|| {
    LIBRARY
        .iter()
        .filter(|(k, _)| {
            !matches!(
                k.as_str(),
                "更新日期" | "页数与张数" | "文件大小" | "印刷精度"
            )
        })
        .map(|(k, v)| (k.as_str(), Regex::new(&v[0]).unwrap()))
        .collect()
});

// Match complete groups before punctuation is folded for literal lookup.
macro_rules! pattern {
    ($name:ident, $source:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($source).unwrap());
    };
}
pattern!(
    PROTECT,
    r"(?i)(?:合集|総集編|总集篇|總集篇|系列|收录|收錄|合訂|合订|前篇|後篇|后篇|上卷|下卷|上篇|下篇|特别篇|完整版|完全版|重制版|增补版|差分|第?\s*[0-9一二三四五六七八九十百]+\s*[卷話话章回集部篇冊册巻]|第\s*[0-9]+\s*[页頁]|\b(?:vol(?:ume)?|part|chapter|ch|ep|season)\.?\s*\d|\b(?:collection|anthology|pack|bonus|extra|special|remake)\b)"
);
pattern!(
    RANGE,
    r"(?:19|20)[0-9]{2}(?:[./_-]?[0-9]{1,2}|年[0-9]{1,2}月?)?(?:年)?\s*(?:[-~〜～–—至到])\s*(?:19|20)[0-9]{2}"
);
pattern!(DATE, &LIBRARY["更新日期"][1]);
pattern!(UPDATE, &LIBRARY["更新日期"][0]);
pattern!(PAGE, &LIBRARY["页数与张数"][0]);
pattern!(
    PAGE_RANGE,
    r"[0-9]+\s*(?:p|pages?|[页頁张張枚])?\s*[-~–—至到]\s*[0-9]+\s*(?:p|pages?|[页頁张張枚])(?:$|\s)"
);
pattern!(SIZE, &LIBRARY["文件大小"][0]);
pattern!(DPI, &LIBRARY["印刷精度"][0]);
pattern!(MEDIA, &LIBRARY["页数与张数"][1]);
pattern!(SPLIT, r"\s*(?:[+|丨,，;/、]|\s+|-(?:\s*))\s*");
pattern!(
    DATE_TOKEN,
    r"^(?:19|20)[0-9]{2}(?:年|[-./_])?[0-9]{0,2}月?(?:[-./_]?[0-9]{1,2}日?)?$"
);
pattern!(
    MIXED,
    r"^(.+?)\s+((?:19|20)[0-9]{2}(?:[-./_]|年)(?:0?[1-9]|1[0-2])月?|(?:19|20)[0-9]{2}(?:0[1-9]|1[0-2]))(?:\s+(.+))?$"
);

pub(super) fn fold(s: &str) -> String {
    s.trim()
        .chars()
        .map(|c| match c {
            '！'..='～' => char::from_u32(c as u32 - 0xfee0).unwrap(),
            '×' => 'x',
            _ => c,
        })
        .collect::<String>()
        .to_lowercase()
}

fn date(s: &str) -> bool {
    let Some(c) = DATE.captures(s) else {
        return false;
    };
    let mut nums = c
        .iter()
        .skip(1)
        .flatten()
        .filter_map(|x| x.as_str().parse::<u32>().ok());
    let (Some(y), Some(m), Some(d)) = (nums.next(), nums.next(), nums.next()) else {
        return false;
    };
    let end = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if y % 400 == 0 || (y % 4 == 0 && y % 100 != 0) => 29,
        2 => 28,
        _ => 0,
    };
    d > 0 && d <= end
}

pub(super) fn protected(s: &str) -> bool {
    PROTECT.is_match(s) || RANGE.is_match(s) || PAGE_RANGE.is_match(s) || DATE_TOKEN.is_match(s)
}

impl Filter {
    fn spec(&self, s: &str) -> bool {
        (self.enabled.contains("页数与张数")
            && PAGE.captures(s).is_some_and(|c| {
                c.iter()
                    .skip(1)
                    .flatten()
                    .any(|v| !v.as_str().trim_matches('0').is_empty())
            }))
            || (self.enabled.contains("文件大小") && SIZE.is_match(s))
            || (self.enabled.contains("印刷精度") && DPI.is_match(s))
    }
    fn metadata(&self, s: &str) -> bool {
        if self.spec(s) {
            return true;
        }
        if self.enabled.contains("更新日期") {
            let body = UPDATE.replace(s, "");
            if (body.len() != s.len() || s.contains(':')) && date(body.trim()) {
                return true;
            }
        }
        self.simple(s)
    }
    fn simple(&self, s: &str) -> bool {
        SIMPLE
            .iter()
            .any(|(term, re)| self.enabled.contains(*term) && re.is_match(s))
    }
    fn combination(&self, s: &str) -> bool {
        if self.metadata(s) || self.literal(s, None) {
            return true;
        }
        // Do not split dates, chapter numbers, or ordinary hyphenated titles.
        if !s.contains(|c: char| c.is_ascii_digit())
            && !s.contains(['/', '+', '丨', '|', ',', '，', '、'])
        {
            return false;
        }
        let parts: Vec<_> = SPLIT.split(s).filter(|v| !v.is_empty()).collect();
        parts.len() > 1
            && parts.iter().all(|v| {
                self.spec(v)
                    || self.simple(v)
                    || self.literal(v, None)
                    || (self.enabled.contains("页数与张数")
                        && MEDIA.is_match(v)
                        && parts.iter().any(|other| self.spec(other)))
            })
    }
    // Custom expressions only run after author extraction and structural protection.
    pub(super) fn classify_title(&self, inner: &str, language: Option<&str>) -> Option<String> {
        let value = self.classify(inner, language)?;
        if !self.custom.is_empty() && value == inner {
            let folded = fold(inner);
            if !protected(&folded)
                && !MIXED.is_match(&folded)
                && self.custom.iter().any(|r| r.is_match(inner.trim()))
            {
                return None;
            }
        }
        Some(value)
    }

    pub(super) fn classify(&self, inner: &str, language: Option<&str>) -> Option<String> {
        let s = fold(inner);
        if protected(&s) {
            return Some(inner.into());
        }
        if let Some(c) = MIXED.captures(&s) {
            if self.combination(&c[1]) && c.get(3).is_none_or(|v| self.combination(v.as_str())) {
                return Some(c[2].to_string());
            }
            return Some(inner.into());
        }
        if self.combination(&s) || language.is_some_and(|v| fold(v) == s) {
            None
        } else {
            Some(inner.into())
        }
    }
}

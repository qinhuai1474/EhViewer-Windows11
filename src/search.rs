use crate::panel::Op;
#[derive(Clone, Default, PartialEq)]
pub struct Filters {
    pub category: i64,
    pub flags: i32,
    pub rating: i32,
    pub from: i32,
    pub to: i32,
}
impl Filters {
    pub fn lines(&self, add: &mut impl FnMut(&str, String, Op)) {
        add("分类", String::new(), Op::Heading);
        for (i, name) in [
            "Misc",
            "Doujinshi",
            "Manga",
            "Artist CG",
            "Game CG",
            "Image Set",
            "Cosplay",
            "Asian Porn",
            "Non-H",
            "Western",
        ]
        .iter()
        .enumerate()
        {
            add(
                name,
                if self.category & (1 << i) == 0 {
                    "包含"
                } else {
                    "排除"
                }
                .into(),
                Op::Category(i),
            )
        }
        add("页数与评分", String::new(), Op::Heading);
        for (k, t) in [
            ("from", "最低页数"),
            ("to", "最高页数"),
            ("rating", "最低评分（2–5）"),
        ] {
            let text = self.value(k);
            add(
                t,
                if text.is_empty() {
                    "不限".into()
                } else {
                    text
                },
                Op::Field(k),
            )
        }
        for (bit, name) in [
            (16, "仅有种子"),
            (128, "仅已除名画廊"),
            (256, "语言"),
            (512, "上传者"),
            (1024, "标签"),
        ] {
            add(
                name,
                if self.flags & bit == 0 {
                    "关闭"
                } else {
                    "开启"
                }
                .into(),
                Op::Flag(bit),
            )
        }
    }
    pub fn value(&self, k: &str) -> String {
        let n = match k {
            "from" => self.from,
            "to" => self.to,
            _ => self.rating,
        };
        if n == 0 {
            String::new()
        } else {
            n.to_string()
        }
    }
    pub fn set(&mut self, k: &str, text: &str) -> Result<(), String> {
        let n = if text.is_empty() {
            0
        } else {
            text.parse::<i32>()
                .ok()
                .filter(|n| *n > 0)
                .ok_or("请输入正整数或留空")?
        };
        match k {
            "from" => self.from = n,
            "to" => self.to = n,
            "rating" if matches!(n, 0 | 2..=5) => self.rating = n,
            _ => return Err("最低评分 2–5".into()),
        }
        Ok(())
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.category == 1023 {
            return Err("请至少选择一个分类".into());
        }
        if self.from > 1000 || self.to > 0 && self.to < 10 {
            return Err("最低页数不超过 1000，最高页数不低于 10".into());
        }
        if self.from > 0
            && self.to > 0
            && (self.to - self.from < 20 || self.from as f64 > self.to as f64 * 0.8)
        {
            return Err("页数差至少 20，最低页数不超过最高页数的 80%".into());
        }
        Ok(())
    }
}
pub fn cursor(base: String, link: Option<String>) -> Option<String> {
    let Some(link) = link else { return Some(base) };
    let base = url::Url::parse(&base).ok()?;
    let mut target = base.join(&link).ok()?;
    if target.origin() != base.origin()
        || !target.username().is_empty()
        || target.password().is_some()
    {
        return None;
    }
    let mut pairs = target
        .query_pairs()
        .filter(|(k, _)| !k.starts_with("f_") && k != "advsearch")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect::<Vec<_>>();
    pairs.extend(
        base.query_pairs()
            .map(|(k, v)| (k.into_owned(), v.into_owned())),
    );
    target.query_pairs_mut().clear().extend_pairs(pairs);
    Some(target.into())
}

use super::*;
pub fn starts(t: &str, total: u32) -> R<Vec<u32>> {
    let mut pages = vec![1];
    for part in t
        .split(|c: char| c.is_whitespace() || ",，、;；".contains(c))
        .filter(|n| !n.is_empty())
    {
        let n = part.parse::<u32>().map_err(|_| "请输入有效页码")?;
        if !(1..=total).contains(&n) {
            return Err("起始页超出画廊范围".into());
        }
        pages.push(n)
    }
    pages.sort_unstable();
    pages.dedup();
    Ok(pages)
}
impl Panel {
    pub(super) fn toggle_source(&mut self, i: usize, h: f32) -> R<()> {
        if let Some(at) = self.order.iter().position(|k| *k == i) {
            self.order.remove(at);
        } else if !self.order.is_empty() && self.rows[i].label != self.src().label {
            return Err("请选择同一标签下的画廊".into());
        } else {
            if self.order.is_empty() && self.name.is_empty() {
                self.name = format!(
                    "{} 合集",
                    self.rows[i].title.chars().take(250).collect::<String>()
                )
            }
            self.order.push(i);
        }
        self.side = self.order.len().saturating_sub(((h - 194.) / 94.) as usize);
        self.loaded = false;
        Ok(())
    }

    pub fn pickable(&self) -> bool {
        matches!(
            self.edit,
            Some(Field(
                "rename_scan_dir" | "download_dir" | "tag_translation_file" | "import"
            ))
        )
    }
    pub(super) fn field(&self, op: Op) -> (String, String) {
        let k = match op {
            Start(n) => return ("修改起始页".into(), n.to_string()),
            Field("folder_query") => return ("搜索文件夹".into(), self.query.clone()),
            Field("name") => return ("合集名称".into(), self.name.clone()),
            Field("starts") => {
                return (
                    "起始页 · 逗号或换行分隔".into(),
                    self.cuts
                        .keys()
                        .map(u32::to_string)
                        .collect::<Vec<_>>()
                        .join(", "),
                )
            }
            Field(k) | Number(k) => k,
            Volume(n) => return (format!("第 {n} 页起 · 文件夹名称"), self.cuts[&n].clone()),
            _ => return Default::default(),
        };
        let prompt = self
            .lines(&Default::default())
            .into_iter()
            .find(|r| r.2 == op)
            .map(|r| r.0)
            .unwrap_or_default();
        let val = match k {
            "starts" => self
                .cuts
                .keys()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", "),
            "name" => self.name.clone(),
            "ipb_member_id" | "ipb_pass_hash" | "igneous" => {
                self.pending_login.get(k).cloned().unwrap_or_default()
            }
            _ if secret(k) || matches!(k, "download_dir" | "tag_translation_file" | "import") => {
                String::new()
            }
            _ if self.page == Advanced => self.advanced.value(k),
            _ => match &json!(self.s)[k] {
                Value::Null => String::new(),
                Value::String(s) => s.clone(),
                v => v.to_string(),
            },
        };
        let extra = match k {
            "cookies" => " · 粘贴 name=value; name=value",
            "download_dir" => " · 输入下载目录，留空恢复默认",
            "rename_scan_dir" => " · 输入目录，留空使用下载目录",
            "import" | "tag_translation_file" => " · 输入文件完整路径",
            "starts" => " · 逗号或换行分隔",
            _ if secret(k) => " · 留空清除",
            _ => "",
        };
        (format!("{prompt}{extra}"), val)
    }
    pub(super) fn parse(&mut self, op: Op, text: &str) -> R<Option<Job>> {
        let t = text.trim();
        if let Start(old) = op {
            let n = t.parse::<u32>().map_err(|_| "请输入有效页码")?;
            if old <= 1
                || n <= 1
                || n > self.src().total
                || self
                    .cuts
                    .range(..old)
                    .next_back()
                    .is_some_and(|(k, _)| n <= *k)
                || self
                    .cuts
                    .range((std::ops::Bound::Excluded(old), std::ops::Bound::Unbounded))
                    .next()
                    .is_some_and(|(k, _)| n >= *k)
            {
                return Err("起始页需要递增且不能超过总页数".into());
            }
            let name = self.cuts.remove(&old).ok_or("分卷不存在")?;
            self.cuts.insert(n, name);
            return Ok(None);
        }
        if op == Field("folder_query") {
            self.query = t.to_owned();
            self.offset = 0;
            self.loaded = false;
            return Ok(None);
        }
        if let Volume(n) = op {
            if t.is_empty() {
                return Err("名称不能为空".into());
            }
            self.cuts.insert(n, t.to_owned());
            return Ok(None);
        }
        let k = match op {
            Field(k) | Number(k) => k,
            _ => return Err("输入项无效".into()),
        };
        if matches!(k, "ipb_member_id" | "ipb_pass_hash" | "igneous") {
            self.pending_login.insert(k, t.into());
            self.invalidate_home();
            return Ok(None);
        }
        if self.page == Advanced {
            self.advanced.set(k, t)?;
            return Ok(None);
        }
        if k == "new_authors" {
            let mut authors = self.s.favorite_authors.clone();
            authors.extend(
                t.split([',', '，', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            );
            return Ok(Some(Job::Set("favorite_authors", json!(authors))));
        }
        if matches!(k, "new_terms" | "new_pattern") {
            if t.is_empty() {
                return Err("请输入内容".into());
            }
            let extra = if k == "new_pattern" {
                vec![format!("regex:{}", t.trim_start_matches("regex:"))]
            } else {
                t.lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            };
            return Ok(Some(self.add_terms(extra)));
        }
        let value = match k {
            "starts" => {
                let pages = super::starts(t, self.src().total)?;
                let title = self.src().title.clone();
                self.cuts = pages
                    .into_iter()
                    .map(|n| {
                        (
                            n,
                            self.cuts.get(&n).cloned().unwrap_or_else(|| title.clone()),
                        )
                    })
                    .collect();
                self.offset = 0;
                return Ok(None);
            }
            "name" => {
                self.name = t.into();
                return Ok(None);
            }
            "import" => return Ok(Some(Job::Inspect(PathBuf::from(t.trim_matches('"'))))),
            _ if matches!(op, Number(_)) => {
                json!(t.parse::<u32>().map_err(|_| "请输入非负整数")?)
            }
            _ => json!(t.trim_matches('"')),
        };
        Ok(Some(Job::Set(k, value)))
    }
}
impl App {
    pub(crate) unsafe fn close_editor(&mut self, h: HWND) {
        let edit = std::mem::take(&mut self.field);
        self.v.panel.edit = None;
        if !edit.is_invalid() {
            let _ = SetWindowTextW(edit, w!(""));
            let _ = DestroyWindow(edit);
            let _ = SetFocus(Some(h));
        }
    }
    pub(crate) unsafe fn position_field(&self) {
        if self.v.panel.edit.is_none() || self.field.is_invalid() {
            return;
        }
        let (x, y, height) = self.v.panel.dialog(self.v.w, self.v.h);
        let (x, y, width, height) = if let Some((x, y, width)) =
            self.v
                .panel
                .inline(self.v.w, self.v.h, &self.v.prefs, self.v.list.scroll)
        {
            (
                x + 7.,
                y + 6.,
                width - if self.v.panel.pickable() { 40. } else { 14. },
                if self.v.panel.page == Grid { 48. } else { 22. },
            )
        } else {
            (x + 32., y + 66., 556., height - 181.)
        };
        let s = self.dpi as f32 / 96.;
        let _ = SetWindowPos(
            self.field,
            None,
            (x * s) as _,
            (y * s) as _,
            (width * s) as _,
            (height * s) as _,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
    unsafe fn editor(&mut self, h: HWND, op: Op) {
        let panel = &mut self.v.panel;
        let (prompt, text) = panel.field(op);
        let multi = matches!(op,Field(k) if multiline(k)||k=="starts");
        let secure = matches!(op,Field(k) if secret(k));
        let style = if multi {
            ES_MULTILINE | ES_WANTRETURN | ES_AUTOVSCROLL
        } else {
            ES_AUTOHSCROLL | if secure { ES_PASSWORD } else { 0 }
        };
        let Ok(edit) = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VISIBLE
                | WINDOW_STYLE(style as u32)
                | if multi { WS_VSCROLL } else { WINDOW_STYLE(0) },
            0,
            0,
            1,
            1,
            Some(h),
            None,
            None,
            None,
        ) else {
            panel.note = "无法打开输入框".into();
            return;
        };
        self.field = edit;
        panel.edit = Some(op);
        panel.prompt = prompt;
        self.position_field();
        let font = SendMessageW(self.edit, WM_GETFONT, None, None);
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as _)), Some(LPARAM(1)));
        SendMessageW(
            edit,
            0xc5,
            Some(WPARAM(if multi { 262144 } else { 8192 })),
            None,
        );
        let _ = SetWindowTextW(edit, &windows::core::HSTRING::from(text));
        let _ = SetFocus(Some(edit));
        if !multi || op == Field("starts") {
            SendMessageW(edit, EM_SETSEL_ID, Some(WPARAM(0)), Some(LPARAM(-1)));
        }
    }
    unsafe fn save_field(&mut self, h: HWND) -> R<Option<Job>> {
        let Some(op) = self.v.panel.edit else {
            return Ok(None);
        };
        let mut value = vec![0u16; GetWindowTextLengthW(self.field).max(0) as usize + 1];
        let n = GetWindowTextW(self.field, &mut value) as usize;
        let text = String::from_utf16_lossy(&value[..n]);
        value.fill(0);
        if self
            .v
            .panel
            .inline(self.v.w, self.v.h, &self.v.prefs, self.v.list.scroll)
            .is_some()
            && self.v.panel.field(op).1 == text
        {
            self.close_editor(h);
            return Ok(None);
        }
        let job = self.v.panel.parse(op, &text)?;
        self.close_editor(h);
        Ok(job)
    }
    pub(crate) unsafe fn panel_cmd(&mut self, h: HWND, op: Op) {
        if self.v.panel.busy {
            return;
        }
        self.v.panel.menu = None;
        self.v.panel.note.clear();
        match self.handle_op(h, op) {
            Ok(Some(job)) => {
                self.v.panel.busy = true;
                if self.backend.as_ref().unwrap().jobs.send(job).is_err() {
                    self.v.panel.busy = false;
                    self.v.panel.note = "后台不可用".into()
                }
            }
            Err(msg) => self.v.panel.note = msg,
            _ => {}
        }
        redraw(h)
    }
    unsafe fn search_existing(&mut self, h: HWND, query: String) {
        self.switch_list(false);
        self.v.tab = 0;
        self.v.query = query;
        self.v.list.scroll = 0.;
        self.reload(h);
    }
    unsafe fn handle_op(&mut self, h: HWND, op: Op) -> R<Option<Job>> {
        let b = self.backend.as_ref().unwrap();
        let v = &mut self.v;
        let p = &mut v.panel;
        let mut job = None;
        match op {
            Category(i) => p.advanced.category ^= 1 << i,
            Flag(i) => p.advanced.flags ^= i,
            Heading => {}
            Field("rating") if p.page == Advanced => p.menu = Some("rating"),
            Field(_) | Number(_) | Volume(_) | Start(_) => {
                if let Start(n) | Volume(n) = op {
                    p.active_volume = p.cuts.keys().position(|k| *k == n).unwrap_or(0);
                }
                self.editor(h, op)
            }
            Browse if p.pickable() => {
                let folder = matches!(p.edit, Some(Field("rename_scan_dir" | "download_dir")));
                let _ = PostMessageW(Some(h), WM_APP + 43, WPARAM(folder as usize), LPARAM(0));
            }
            Browse => {}
            Save => return self.save_field(h),
            Cancel => self.close_editor(h),
            Abort => {
                p.job = None;
                p.confirm.clear()
            }
            Accept => job = p.job.take(),
            Back => {
                let page = match p.page {
                    Grid => {
                        p.cuts = std::mem::take(&mut p.saved_cuts);
                        Cuts
                    }
                    Cuts => Split,
                    _ => Home,
                };
                p.change(page)
            }
            Go(page) => {
                if page == Grid {
                    p.saved_cuts = p.cuts.clone();
                    p.at = 0
                }
                p.change(page)
            }
            Step(d) => p.scroll(d * Panel::limit(v.h) as i32, v.w, v.h, &v.prefs),
            Toggle("backup_full") => {
                p.full_backup = !p.full_backup;
                p.invalidate_home();
            }
            Toggle(k) => {
                job = Some(Job::Set(
                    k,
                    json!(!json!(p.s)[k].as_bool().unwrap_or(false)),
                ))
            }
            Dismiss => p.menu = None,
            Cycle(k, _) => p.menu = Some(k),

            Pick("rating", n) => p.advanced.rating = n as i32,
            Pick("filter", n) => {
                p.rename_focus = None;
                p.filter = n;
                p.offset = 0
            }
            Pick("folders", n) => {
                p.label = p.labels()[n].to_owned();
                p.query.clear();
                p.order.clear();
                p.name.clear();
                p.offset = 0;
                p.side = 0;
                p.invalidate()
            }
            Pick(k, n) => match k {
                "start" => {
                    job = Some(Job::Set(
                        "reading_start_position",
                        json!(if n == 0 { "resume" } else { "first" }),
                    ))
                }
                "direction" => {
                    v.prefs.direction = n as u8;
                    v.rtl = v.prefs.direction == 1;
                    job = Some(Job::Set(
                        "reading_direction",
                        json!(["ltr", "rtl", "vertical"][v.prefs.direction as usize]),
                    ));
                    self.save_prefs()
                }
                "zoom" => {
                    v.prefs.zoom = n as u8;
                    job = Some(Job::Set(
                        "zoom_mode",
                        json!(
                            [
                                "original",
                                "fit_width",
                                "fit_height",
                                "fit_screen",
                                "custom"
                            ][v.prefs.zoom as usize]
                        ),
                    ));
                    self.save_prefs()
                }
                _ => job = Some(Job::Set(k, json!(n))),
            },
            Open(kind) => {
                let path = match kind {
                    "scan" if !p.s.rename_scan_dir.is_empty() => {
                        PathBuf::from(&p.s.rename_scan_dir)
                    }
                    "output" => {
                        let (path, split) = p.output.as_ref().ok_or("目录不可用")?;
                        let path = if *split {
                            path.parent().ok_or("目录不可用")?
                        } else {
                            path.as_path()
                        };
                        if !path.canonicalize().is_ok_and(|dir| {
                            b.folder
                                .canonicalize()
                                .is_ok_and(|root| dir.starts_with(root))
                        }) {
                            return Err("目录不可用".into());
                        }
                        path.to_path_buf()
                    }
                    "backup" => b.prefs.with_file_name("Backups"),
                    _ => b.folder.clone(),
                };
                if kind == "backup" {
                    std::fs::create_dir_all(&path).map_err(|_| "无法创建备份目录")?
                }
                if !path.is_absolute() || !path.is_dir() {
                    return Err("目录不可用".into());
                }
                std::process::Command::new("explorer.exe")
                    .arg(path)
                    .spawn()
                    .map_err(|_| "无法打开目录")?;
            }
            Scan => job = Some(Job::Rename(None)),
            Filter => {
                p.menu = Some("filter");
            }
            All => {
                let ids: Vec<_> = p
                    .rename
                    .entries
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| {
                        r.status == "renamed" && (p.filter == 0 || state(r) == p.filter)
                    })
                    .map(|(i, _)| i)
                    .collect();
                if ids.iter().all(|i| p.selected.contains(i)) {
                    for i in ids {
                        p.selected.remove(&i);
                    }
                } else {
                    p.selected.extend(ids)
                }
            }
            DeleteSearch(i) => {
                p.history.remove(i);
                p.offset = 0;
                p.store_history(&b.prefs)
            }
            Fold(k) => {
                if !p.expanded.insert(k) {
                    p.expanded.remove(&k);
                }
                p.invalidate_home();
            }
            RemoveAuthor(i) => {
                let name = p.lines(&v.prefs)[i].0.clone();
                let mut authors = p.s.favorite_authors.clone();
                authors.retain(|a| *a != name);
                job = Some(Job::Set("favorite_authors", json!(authors)));
            }
            Chip(author, i) => {
                let t = p.lines(&v.prefs)[i].0.clone();
                if author {
                    self.search_existing(h, t)
                } else {
                    let mut tags = p.terms();
                    if tags.contains(&t) {
                        tags.retain(|a| *a != t)
                    } else {
                        tags.push(t)
                    }
                    if tags.is_empty() {
                        return Err("清空后会恢复默认，请至少保留一项".into());
                    }
                    job = Some(Job::Set("rename_filter_terms", json!(tags)))
                }
            }
            Choose(i) => match p.page {
                History => {
                    let query = p.history[i].clone();
                    self.search_existing(h, query)
                }

                Rename => {
                    p.rename_focus = Some(i);
                    if p.rename.entries[i].status == "renamed" && !p.selected.insert(i) {
                        p.selected.remove(&i);
                    }
                }
                Split => {
                    p.order = vec![i];
                    p.active_volume = 0;
                    p.cuts.clear();
                    p.cuts.insert(1, p.src().title.clone());
                    p.change(Cuts)
                }
                Merge => p.toggle_source(i, v.h)?,
                _ => {}
            },
            Locate(i) => {
                p.active_volume = i;
                if i < p.offset || i >= p.offset + ((v.h - 385.) / 46.).floor().max(1.) as usize {
                    p.offset = i
                }
            }
            Side(d) => {
                p.side = p
                    .side
                    .saturating_add_signed(d as isize)
                    .min(p.order.len().saturating_sub(((v.h - 194.) / 94.) as usize));
                p.loaded = false
            }
            Move(i) => {
                if i > 0 {
                    p.order.swap(i - 1, i);
                    p.loaded = false
                }
            }
            Cut(n) => {
                if n != 1 && p.cuts.remove(&n).is_none() {
                    p.cuts.insert(n, p.src().title.clone());
                }
            }
            Action(k) => match k {
                "prev_parts" | "next_parts" => {
                    if let Some(count) = p.confirm_count() {
                        let capacity = Panel::confirm_capacity(v.h);
                        if k == "prev_parts" {
                            p.confirm_start = p.confirm_start.saturating_sub(capacity)
                        } else if p.confirm_start + capacity < count {
                            p.confirm_start += capacity;
                        }
                    }
                }
                "clear_order" => {
                    p.order.clear();
                    p.side = 0;
                    p.name.clear();
                    p.loaded = false
                }
                "labels" => {
                    p.menu = Some("folders");
                    p.list_top = 0;
                }
                "refresh_sources" => job = Some(Job::List(p.page == Merge)),
                "reset_cuts" => {
                    p.active_volume = 0;
                    p.cuts.clear();
                    p.cuts.insert(1, p.src().title.clone());
                    p.offset = 0
                }
                "add_cut" => {
                    let n = p
                        .cuts
                        .keys()
                        .next_back()
                        .copied()
                        .unwrap_or(1)
                        .saturating_add(1);
                    if n > p.src().total {
                        return Err("已到最后一页".into());
                    }
                    p.cuts.insert(n, p.src().title.clone());
                    p.active_volume = p.cuts.len() - 1;
                    p.offset = p.cuts.len().saturating_sub(((v.h - 385.) / 46.) as usize);
                }
                "split" | "merge" => job = Some(Job::List(k == "merge")),
                "merge_keep" => {
                    job = Some(Job::Set(
                        "merge_keep_sources",
                        json!(!p.s.merge_keep_sources),
                    ))
                }
                "keep" => {
                    p.keep = !p.keep;
                    std::fs::write(b.prefs.with_file_name("keep"), [p.keep as u8])
                        .map_err(|_| "无法保存偏好")?
                }
                "complete_defaults" => job = Some(p.add_terms(naming::default_filter_terms())),
                "defaults" => p.ask(
                    "恢复内置过滤标签库？".into(),
                    Job::Set("rename_filter_terms", json!([])),
                ),
                "login" => {
                    if p.pending_login.is_empty() {
                        return Err("没有待保存的修改".into());
                    }
                    let patch = std::mem::take(&mut p.pending_login);
                    p.invalidate_home();
                    job = Some(Job::Set("login_patch", json!(patch)))
                }
                "stats" => job = Some(Job::Index(k)),
                "rebuild" => job = Some(Job::Index(k)),
                "clear" => p.ask("清空已下载画廊索引？不会删除文件".into(), Job::Index(k)),
                "verify" => job = Some(Job::Verify),
                "diag" => job = Some(Job::Diag),
                "check" => job = Some(Job::Check),
                "logout" => p.ask(
                    "清除当前登录凭据？".into(),
                    Job::Set("clear_login", Value::Null),
                ),
                "export" => job = Some(Job::Export(p.full_backup)),
                "cache" => {
                    v.list = Default::default();
                    v.other = Default::default();
                    self.rt = None;
                    p.note = "已释放图片缓存".into()
                }
                "include" => p.advanced.category = 0,
                "invert" => p.advanced.category ^= 1023,
                "time" | "name_order" => {
                    p.alphabetical = k == "name_order";
                    p.offset = 0;
                    p.store_history(&b.prefs)
                }
                "wipe" => {
                    p.history.clear();
                    p.offset = 0;
                    p.store_history(&b.prefs)
                }
                "reset" => p.advanced = Default::default(),
                _ => {}
            },
            Apply => match p.page {
                Rename => {
                    if p.selected.is_empty() {
                        return Err("没有选择可重命名的项目".into());
                    }
                    job = Some(Job::Rename(Some(p.selected.iter().copied().collect())));
                }
                Grid => {
                    p.saved_cuts.clear();
                    p.change(Cuts)
                }
                Merge => {
                    if p.order.len() < 2 {
                        return Err("请至少选择两项".into());
                    }

                    if p.name.trim().is_empty() {
                        return Err("请输入合并目录名".into());
                    }
                    let delete = !p.s.merge_keep_sources;
                    let merge = Job::Merge(
                        p.order.iter().map(|&i| p.rows[i].clone()).collect(),
                        p.name.clone(),
                        delete,
                    );
                    if delete {
                        p.ask(
                            format!("合并校验通过后将永久删除以下 {} 个原文件夹", p.order.len()),
                            merge,
                        )
                    } else {
                        job = Some(merge)
                    }
                }
                Cuts => {
                    if p.cuts.len() < 2 {
                        return Err("请添加分卷起始页".into());
                    }
                    if p.cuts
                        .values()
                        .any(|name| !ehviewer_native::split::valid_name(name))
                    {
                        return Err("文件夹名称无效".into());
                    }
                    let parts: Vec<_> = p
                        .cuts
                        .iter()
                        .map(|(&start, name)| Volume {
                            start,
                            name: name.clone(),
                        })
                        .collect();
                    if parts
                        .iter()
                        .map(|v| v.name.to_uppercase())
                        .collect::<HashSet<_>>()
                        .len()
                        != parts.len()
                    {
                        return Err("请为每卷填写不同的文件夹名称".into());
                    }
                    let split = Job::Split(p.src().clone(), parts, p.keep);
                    if p.keep {
                        job = Some(split)
                    } else {
                        p.ask(
                            format!(
                                "拆分校验通过后永久删除：{} / {}",
                                p.src().label,
                                p.src().folder
                            ),
                            split,
                        )
                    }
                }
                Advanced => {
                    p.advanced.validate()?;
                    v.search = p.advanced.clone();
                    p.change(Home);
                    v.list.scroll = 0.;
                    self.reload(h)
                }
                _ => {}
            },
        }
        Ok(job)
    }
}
pub unsafe fn pick(h: HWND, folder: bool) -> Option<String> {
    use windows::Win32::UI::Shell::*;
    let dialog: IFileOpenDialog =
        CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
    let mut options =
        dialog.GetOptions().ok()? | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT | FOS_PATHMUSTEXIST;
    options |= if folder {
        FOS_PICKFOLDERS
    } else {
        FOS_FILEMUSTEXIST
    };
    dialog.SetOptions(options).ok()?;
    dialog.Show(Some(h)).ok()?;
    let ptr = dialog
        .GetResult()
        .ok()?
        .GetDisplayName(SIGDN_FILESYSPATH)
        .ok()?;
    let path = ptr.to_string().ok();
    CoTaskMemFree(Some(ptr.0.cast()));
    path
}

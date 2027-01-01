use super::*;
use crate::db::{Db, DownloadState};

pub(super) fn cover(root: &Path, label: &str, folder: &str) -> Result<Vec<u8>, String> {
    if !valid_name(label) || !valid_name(folder) || folder.starts_with(".merge-") {
        return Err("目录无效".into());
    }
    let parent = root.join(label);
    let dir = parent.join(folder);
    if !normal_dir(&parent) || !normal_dir(&dir) {
        return Err("目录不可用".into());
    }
    // Split volumes have no metadata. Only ever read the first numbered image.
    page_bytes(&dir, 1, 1)
}

#[derive(Deserialize)]
pub(crate) struct Input {
    pub(super) folder: String,
    pub(super) total: u32,
    pub(super) gid: u64,
}

pub(super) fn unfinished(db: &Db) -> Result<HashSet<PathBuf>, String> {
    Ok(db
        .list_downloads()
        .map_err(|_| "无法检查下载状态")?
        .into_iter()
        .filter(|r| r.state != DownloadState::Finish.as_i32() && !r.dir.is_empty())
        .map(|r| PathBuf::from(r.dir))
        .collect())
}

pub(super) fn merge(
    root: &Path,
    label: &str,
    inputs: &[Input],
    name: &str,
    blocked: &HashSet<PathBuf>,
    db: &Db,
    delete_sources: bool,
) -> Result<(PathBuf, String), String> {
    if inputs.len() < 2 {
        return Err("请至少选择两个文件夹".into());
    }
    if !valid_name(label) || !valid_name(name) || name.starts_with(".merge-") {
        return Err("目录名称无效".into());
    }
    let parent = root.join(label);
    if !normal_dir(&parent) {
        return Err("下载目录不可用".into());
    }
    let out = parent.join(name);
    if out.try_exists().map_err(|_| "无法检查输出目录")? {
        return Err("同名文件夹已存在".into());
    }
    let mut seen = HashSet::new();
    let mut plan = Vec::new();
    let mut total = 0u32;
    for (i, input) in inputs.iter().enumerate() {
        let n = i + 1;
        if !valid_name(&input.folder)
            || input.folder.starts_with(".merge-")
            || !seen.insert(input.folder.to_uppercase())
        {
            return Err(format!("第 {n} 项目录无效或重复"));
        }
        let dir = parent.join(&input.folder);
        if blocked.contains(&dir)
            || !gallery_source(&dir, true).is_some_and(|s| {
                s.folder == input.folder && s.gid == input.gid && s.total == input.total
            })
        {
            return Err(format!("第 {n} 项未完成或已变化，请刷新"));
        }
        let pages =
            inspect_pages(&dir, Some(input.total), true).map_err(|e| format!("第 {n} 项：{e}"))?;
        total = total
            .checked_add(input.total)
            .filter(|v| *v <= 99_999_999)
            .ok_or("合并页数超出八位编号范围")?;
        plan.push((dir, pages));
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "时间异常")?
        .as_nanos();
    let tmp = parent.join(format!(".merge-{stamp}"));
    fs::create_dir(&tmp).map_err(|_| "无法创建临时目录")?;
    let result = (|| {
        let mut next = 0;
        for (i, (dir, pages)) in plan.iter().enumerate() {
            if !normal_dir(dir) {
                return Err("源目录已变化".to_string());
            }
            for (index, ext) in pages.iter().enumerate() {
                let src = dir.join(image_filename(index as u32, ext));
                let dst = tmp.join(image_filename(next, ext));
                let error = || {
                    format!(
                        "第 {} 项第 {} 页复制失败，请检查源文件及磁盘空间",
                        i + 1,
                        index + 1
                    )
                };
                let meta = fs::symlink_metadata(&src).map_err(|_| error())?;
                if !meta.is_file()
                    || meta.len() == 0
                    || fs::copy(&src, &dst).ok() != Some(meta.len())
                {
                    return Err(error());
                }
                next += 1;
            }
        }
        // Local marker only: never copy credentials or claim a remote gallery ID.
        fs::write(tmp.join(MERGE_MARKER), total.to_string()).map_err(|_| "无法保存合集信息")?;
        if out.try_exists().map_err(|_| "无法检查输出目录")? {
            return Err("同名文件夹已存在".into());
        }
        fs::rename(&tmp, &out).map_err(|_| "无法保存合集，源目录已保留")?;
        let status = if delete_sources {
            match remove_verified(db, &out, inputs, &plan, total) {
                Ok(()) => "原文件夹已删除",
                Err(reason) => reason,
            }
        } else {
            "原文件夹已保留"
        };
        Ok((out, format!("已合并，{status}")))
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result
}

// Never remove a source before the entire published collection matches.
fn remove_verified(
    db: &Db,
    out: &Path,
    inputs: &[Input],
    plan: &[(PathBuf, Vec<String>)],
    total: u32,
) -> Result<(), &'static str> {
    let changed = "原文件夹有变动或额外文件，全部保留";
    let mismatch = "合集校验失败，原文件夹已保留";
    let checked = gallery_source(out, true).ok_or(mismatch)?;
    if checked.total != total || checked.gid != 0 || !normal_dir(out.parent().ok_or(mismatch)?) {
        return Err(mismatch);
    }
    let pages = inspect_pages(out, Some(total), true).map_err(|_| mismatch)?;
    let mut markers = Vec::new();
    let mut next = 0;
    for (input, (dir, exts)) in inputs.iter().zip(plan) {
        if !gallery_source(dir, true).is_some_and(|s| s.gid == input.gid && s.total == input.total)
            || inspect_pages(dir, Some(input.total), true).as_ref() != Ok(exts)
        {
            return Err(changed);
        }
        let marker = if input.gid != 0 {
            Some(SPIDER_INFO_FILENAME)
        } else if dir.join(MERGE_MARKER).try_exists().map_err(|_| changed)? {
            Some(MERGE_MARKER)
        } else {
            None
        };
        if fs::read_dir(dir).map_err(|_| changed)?.count()
            != exts.len() + usize::from(marker.is_some())
        {
            return Err(changed);
        }
        markers.push(marker);
        for (i, ext) in exts.iter().enumerate() {
            let src = dir.join(image_filename(i as u32, ext));
            let dst = out.join(image_filename(next as u32, ext));
            if pages.get(next) != Some(ext)
                || fs::read(src).map_err(|_| mismatch)? != fs::read(dst).map_err(|_| mismatch)?
            {
                return Err(mismatch);
            }
            next += 1;
        }
    }
    if next != pages.len() {
        return Err(mismatch);
    }
    let partial = "部分原文件夹删除失败，请检查原目录";
    let mut cleanup_failed = false;
    for ((dir, exts), marker) in plan.iter().zip(markers) {
        if !normal_dir(dir) || !normal_dir(out) {
            return Err(partial);
        }
        for (i, ext) in exts.iter().enumerate() {
            fs::remove_file(dir.join(image_filename(i as u32, ext))).map_err(|_| partial)?;
        }
        if let Some(marker) = marker {
            fs::remove_file(dir.join(marker)).map_err(|_| partial)?;
        }
        fs::remove_dir(dir).map_err(|_| partial)?;
        if db.removed_merge_folder(dir).is_err() {
            cleanup_failed = true;
        }
    }
    if cleanup_failed {
        Err("原文件夹已删除，下载记录清理失败")
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_reads_only_local_first_page() {
        let root = std::env::temp_dir().join(format!("merge-cover-{}", std::process::id()));
        let dir = root.join("已完成/分卷");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("00000002.gif"), b"GIF89a-second").unwrap();
        assert!(cover(&root, "已完成", "分卷").is_err());
        fs::write(dir.join("00000001.gif"), b"invalid").unwrap();
        assert!(cover(&root, "已完成", "分卷").is_err());
        fs::write(dir.join("00000001.gif"), b"GIF89a-first").unwrap();
        assert_eq!(cover(&root, "已完成", "分卷").unwrap(), b"GIF89a-first");
        assert!(cover(&root, "..", "分卷").is_err());
        assert!(cover(&root, "已完成", "../分卷").is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn merge_split_roundtrip_and_guards() {
        let root = std::env::temp_dir().join(format!("merge-test-{}", std::process::id()));
        let parent = root.join("已完成");
        let a = parent.join("分卷");
        let b = parent.join("7-原名");
        fs::create_dir_all(&a).unwrap();
        fs::create_dir(&b).unwrap();
        fs::write(a.join("00000001.png"), b"first").unwrap();
        fs::write(b.join("00000001.jpg"), b"second").unwrap();
        SpiderInfo {
            gid: 7,
            pages: 2,
            ..Default::default()
        }
        .write(&b.join(SPIDER_INFO_FILENAME))
        .unwrap();
        let mut inputs = vec![
            Input {
                folder: "分卷".into(),
                total: 1,
                gid: 0,
            },
            Input {
                folder: "7-原名".into(),
                total: 2,
                gid: 7,
            },
        ];
        let db = Db::open(Path::new(":memory:")).unwrap();
        let run = |items: &[Input], name: &str| {
            merge(&root, "已完成", items, name, &HashSet::new(), &db, false).map(|r| r.0)
        };
        assert!(run(&inputs, "合集").is_err());
        assert!(!parent.join("合集").exists());
        fs::write(b.join("00000002.gif"), b"third").unwrap();
        assert_eq!(list_sources(&root, true).unwrap().len(), 2);
        for bad in ["../escape", "NUL", "分卷", ""] {
            assert!(run(&inputs, bad).is_err());
        }
        assert!(run(&inputs[..1], "合集").is_err());
        assert!(merge(
            &root,
            "已完成",
            &inputs,
            "合集",
            &HashSet::from([a.clone()]),
            &db,
            true
        )
        .is_err());
        for bad in ["分卷", "../分卷"] {
            inputs[1].folder = bad.into();
            assert!(run(&inputs, "合集").is_err());
        }
        inputs[1].folder = "7-原名".into();
        let out = run(&inputs, "合集").unwrap();
        assert!(run(&inputs, "合集").is_err());
        assert_eq!(fs::read(out.join("00000001.png")).unwrap(), b"first");
        assert_eq!(fs::read(out.join("00000002.jpg")).unwrap(), b"second");
        assert_eq!(fs::read(out.join("00000003.gif")).unwrap(), b"third");
        assert!(a.join("00000001.png").exists() && b.join(SPIDER_INFO_FILENAME).exists());
        assert!(!out.join(SPIDER_INFO_FILENAME).exists());
        assert_eq!(resolve(&root, "已完成", "合集", 0, 3).unwrap(), out);
        let plan = [
            (a.clone(), vec!["png".into()]),
            (b.clone(), vec!["jpg".into(), "gif".into()]),
        ];
        fs::write(out.join("00000003.gif"), b"wrong").unwrap();
        assert!(remove_verified(&db, &out, &inputs, &plan, 3).is_err());
        assert!(a.join("00000001.png").exists() && b.join("00000002.gif").exists());
        fs::write(b.join("extra.txt"), b"keep").unwrap();
        let (_, msg) = merge(&root, "已完成", &inputs, "保护", &HashSet::new(), &db, true).unwrap();
        assert!(msg.contains("全部保留") && a.exists() && b.exists());
        fs::remove_file(b.join("extra.txt")).unwrap();
        let (_, msg) = merge(
            &root,
            "已完成",
            &inputs,
            "删除测试",
            &HashSet::new(),
            &db,
            true,
        )
        .unwrap();
        assert!(msg.contains("已删除") && !a.exists() && !b.exists());
        assert_eq!(
            fs::read(parent.join("删除测试/00000003.gif")).unwrap(),
            b"third"
        );
        let parts = [
            Volume {
                start: 1,
                name: "A".into(),
            },
            Volume {
                start: 2,
                name: "B".into(),
            },
        ];
        copy_volumes(&out, 0, &parts, &inspect(&out, 3).unwrap()).unwrap();
        assert_eq!(fs::read(parent.join("B/00000001.jpg")).unwrap(), b"second");
        fs::remove_dir_all(root).unwrap();
    }
}

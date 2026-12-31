//! Disk layout (port of SXJ `SpiderDen`) and the `.ehviewer` index (SXJ `SpiderInfo`).
//! Gallery folder: `<gid>-<sanitized title>`, page files `%08d.<ext>`, plus `.ehviewer`.

use std::path::{Path, PathBuf};

pub const SPIDER_INFO_FILENAME: &str = ".ehviewer";

/// Folder name used when a download has no label yet (mirrors the frontend's
/// `DEFAULT_LABEL`), so every gallery still nests under a label sub-folder.
pub const DEFAULT_LABEL_DIR: &str = "默认";

/// Extensions recognised when scanning for already-downloaded pages.
pub const IMAGE_EXTS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp"];

/// Keeps filename-safe characters, replacing everything else (mirrors SXJ `sanitizeFilename`).
pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches(|c| c == ' ' || c == '.').to_string();
    if trimmed.is_empty() {
        "gallery".to_string()
    } else {
        trimmed
    }
}

/// Gallery download folder name: `<gid>-<sanitized title>`.
pub fn gallery_dir_name(gid: u64, title: &str) -> String {
    format!("{}-{}", gid, sanitize_filename(title))
}

/// Label sub-folder name: sanitized label, falling back to `DEFAULT_LABEL_DIR`
/// when the label is empty so the download is grouped under the default folder.
pub fn label_dir_name(label: &str) -> String {
    if label.trim().is_empty() {
        DEFAULT_LABEL_DIR.to_string()
    } else {
        sanitize_filename(label)
    }
}

/// Full download folder for a gallery under its label sub-folder:
/// `<root>/<label>/<gid>-<sanitized title>`. Single entry point used by
/// downloads, deletion, migration and relabelling.
pub fn gallery_download_path(root: &Path, label: &str, gid: u64, title: &str) -> PathBuf {
    root.join(label_dir_name(label))
        .join(gallery_dir_name(gid, title))
}

/// Page file name (1-based, zero padded to 8), e.g. `00000001.jpg`.
pub fn image_filename(index: u32, ext: &str) -> String {
    format!("{:08}.{}", index + 1, ext.trim_start_matches('.'))
}

/// One directory snapshot for both progress and scheduling. Multiple image
/// formats for one page count only once; partial writes have non-page names.
pub(super) fn completed_pages(
    dir: &Path,
    total: u32,
) -> std::io::Result<std::collections::HashSet<u32>> {
    scan(dir,total,false)
}

pub(super) fn repair_scan(dir:&Path,total:u32)->std::io::Result<std::collections::HashSet<u32>>{
    scan(dir,total,true)
}

fn scan(dir:&Path,total:u32,repair:bool)->std::io::Result<std::collections::HashSet<u32>>{
    use std::io::Read;
    let mut pages = std::collections::HashSet::new();
    let mut quarantine=Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some((stem, ext)) = name.to_str().and_then(|n| n.split_once('.')) else {
            continue;
        };
        if !IMAGE_EXTS.iter().any(|e| e.eq_ignore_ascii_case(ext)) {
            continue;
        }
        let Ok(page) = stem.parse::<u32>() else {
            continue;
        };
        if page == 0 || page > total || stem != format!("{page:08}") {
            continue;
        }
        if entry.file_type()?.is_file() {
            let mut file=std::fs::File::open(entry.path())?;
            let mut head=[0;16];
            let len=file.metadata()?.len().min(16) as usize;
            file.read_exact(&mut head[..len])?;
            if (detect_image_ext(&head[..len]).is_none() || !pages.insert(page-1)) && repair {
                quarantine.push(entry.path());
            }
        }
    }
    for path in quarantine {
        for n in 0u64.. {
            let backup=path.with_file_name(format!("{}.invalid-{n}",path.file_name().unwrap().to_string_lossy()));
            if !backup.try_exists()? {std::fs::rename(&path,backup)?;break}
        }
    }
    Ok(pages)
}

pub fn scan_completed_pages(dir: &Path, total: u32) -> u32 {
    completed_pages(dir, total).map_or(0, |pages| pages.len() as u32)
}

/// Writes a downloaded page to disk (temp file + rename for atomicity).
pub fn write_image(dir: &Path, index: u32, bytes: &[u8]) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let ext = detect_image_ext(bytes).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "downloaded payload is not a valid image",
        )
    })?;
    let path = dir.join(image_filename(index, ext));
    let tmp = dir.join(format!(".tmp-{:08}", index));
    if path.try_exists()? {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    let result = std::fs::write(&tmp, bytes).and_then(|_| std::fs::rename(&tmp, &path));
    if let Err(err) = result {
        let _ = std::fs::remove_file(&tmp);
        return Err(err);
    }
    Ok(path)
}

/// Best-effort image-type detection by magic bytes. HTML / unrecognizable
/// payloads return `None` so callers never save a `.bin` file.
pub fn detect_image_ext(bytes: &[u8]) -> Option<&'static str> {
    if looks_like_html(bytes) {
        return None;
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some("jpg")
    } else if bytes.len() >= 8
        && bytes[0] == 0x89
        && bytes[1] == b'P'
        && bytes[2] == b'N'
        && bytes[3] == b'G'
    {
        Some("png")
    } else if bytes.len() >= 4 && &bytes[0..4] == b"GIF8" {
        Some("gif")
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("webp")
    } else if bytes.len() >= 2 && &bytes[0..2] == b"BM" {
        Some("bmp")
    } else {
        None
    }
}

/// HTML pages (invalid image responses) start with a `<` tag when served raw.
fn looks_like_html(bytes: &[u8]) -> bool {
    let head = bytes.get(..256).unwrap_or(bytes);
    if head.first() != Some(&b'<') {
        return false;
    }
    let text = String::from_utf8_lossy(head).to_ascii_lowercase();
    text.contains("<html") || text.contains("<!doctype") || text.contains("<body")
}

/// The `.ehviewer` index file: SXJ `SpiderInfo` format (VERSION 2 header + pToken map).
#[derive(Debug, Clone)]
pub struct SpiderInfo {
    pub start_page: u32,
    pub gid: u64,
    pub token: String,
    pub preview_pages: i32,
    pub preview_per_page: i32,
    pub pages: i32,
    pub p_tokens: Vec<(u32, String)>,
}

impl Default for SpiderInfo {
    fn default() -> Self {
        Self {
            start_page: 0,
            gid: 0,
            token: String::new(),
            preview_pages: 0,
            preview_per_page: 0,
            pages: 0,
            p_tokens: Vec::new(),
        }
    }
}

impl SpiderInfo {
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        let mut s = String::new();
        s.push_str("VERSION2\n");
        s.push_str(&format!("{:08x}\n", self.start_page));
        s.push_str(&format!("{}\n", self.gid));
        s.push_str(&self.token);
        s.push('\n');
        s.push_str("1\n");
        s.push_str(&format!("{}\n", self.preview_pages));
        s.push_str(&format!("{}\n", self.preview_per_page));
        s.push_str(&format!("{}\n", self.pages));
        for (idx, tok) in &self.p_tokens {
            if tok.is_empty() {
                continue;
            }
            s.push_str(&format!("{} {}\n", idx, tok));
        }
        std::fs::write(path, s)
    }

    pub fn read(path: &Path) -> Option<SpiderInfo> {
        let raw = std::fs::read_to_string(path).ok()?;
        let mut lines = raw.lines();
        lines.next()?; // VERSION1/VERSION2
        let mut info = SpiderInfo::default();
        let start_line = lines.next()?;
        info.start_page = u32::from_str_radix(start_line.trim(), 16).ok()?;
        info.gid = lines.next()?.trim().parse().ok()?;
        info.token = lines.next()?.trim().to_string();
        let _ = lines.next()?; // always "1"
        info.preview_pages = lines.next()?.trim().parse().ok()?;
        info.preview_per_page = lines.next()?.trim().parse().ok()?;
        info.pages = lines.next()?.trim().parse().ok()?;
        for line in lines {
            let mut it = line.trim().split_whitespace();
            if let (Some(i), Some(t)) = (it.next(), it.next()) {
                if let Ok(ix) = i.parse::<u32>() {
                    info.p_tokens.push((ix, t.to_string()));
                }
            }
        }
        Some(info)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize() {
        assert_eq!(sanitize_filename("My: Gallery / v1"), "My_ Gallery _ v1");
        assert_eq!(sanitize_filename("   "), "gallery");
    }

    #[test]
    fn dir_and_file_names() {
        assert_eq!(gallery_dir_name(42, "Hello World!"), "42-Hello World_");
        assert_eq!(image_filename(0, "jpg"), "00000001.jpg");
        assert_eq!(image_filename(11, ".png"), "00000012.png");
    }

    #[test]
    fn label_dirs() {
        // Empty / whitespace labels fall back to the default folder.
        assert_eq!(label_dir_name(""), DEFAULT_LABEL_DIR);
        assert_eq!(label_dir_name("   "), DEFAULT_LABEL_DIR);
        // Normal labels are preserved; special characters are sanitized.
        assert_eq!(label_dir_name("Favorite"), "Favorite");
        assert_eq!(label_dir_name("A/B:C"), "A_B_C");
        let p = gallery_download_path(Path::new("R"), "", 42, "Hello World!");
        assert_eq!(
            p,
            Path::new("R")
                .join(DEFAULT_LABEL_DIR)
                .join("42-Hello World_")
        );
        let p = gallery_download_path(Path::new("R"), "Fav", 7, "Caf_");
        assert_eq!(p, Path::new("R").join("Fav").join("7-Caf_"));
    }
    #[test]
    fn roundtrip_spider_info() {
        let dir = std::env::temp_dir().join(format!("ehv-si-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(SPIDER_INFO_FILENAME);
        let info = SpiderInfo {
            start_page: 3,
            gid: 987654321,
            token: "abc123def".into(),
            preview_pages: 4,
            preview_per_page: 20,
            pages: 80,
            p_tokens: vec![(0, "tok0".into()), (19, "tok19".into())],
        };
        info.write(&path).unwrap();
        let read = SpiderInfo::read(&path).unwrap();
        assert_eq!(read.gid, info.gid);
        assert_eq!(read.token, info.token);
        assert_eq!(read.pages, 80);
        assert_eq!(
            read.p_tokens,
            vec![(0, "tok0".into()), (19, "tok19".into())]
        );
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn scan_completed() {
        let dir = std::env::temp_dir().join(format!("ehv-scan-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        write_image(&dir, 0, &[0xFF, 0xD8, 0xFF, 0x00]).unwrap();
        write_image(&dir, 2, &b"GIF89a".to_vec()).unwrap();
        assert_eq!(scan_completed_pages(&dir, 4), 2);
        assert_eq!(
            completed_pages(&dir, 4).unwrap(),
            [0, 2].into_iter().collect()
        );
        assert_eq!(image_filename(0, "bin"), "00000001.bin");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn sparse_resume_ignores_duplicates_temporary_files_and_directories() {
        let dir = std::env::temp_dir().join(format!("ehv-sparse-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for name in [
            "00000001.jpg",
            "00000001.PNG",
            "00001000.WeBp",
            "00000000.png",
            "00001001.gif",
            "00000002.jpg.tmp",
            ".tmp-00000003",
            "4.jpg",
            "00000003.bin",
        ] {
            std::fs::write(dir.join(name), b"GIF89a-fixture").unwrap();
        }
        std::fs::create_dir(dir.join("00000005.bmp")).unwrap();
        assert_eq!(
            completed_pages(&dir, 1000).unwrap(),
            [0, 999].into_iter().collect()
        );
        assert_eq!(scan_completed_pages(&dir, 0), 0);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(completed_pages(&dir, 1000).is_err());
    }

    #[test]
    fn repair_keeps_bad_and_duplicate_files() {
        let dir=std::env::temp_dir().join(format!("ehv-check-{}",std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        for (f,data) in [("00000001.jpg","html"),("00000002.gif","GIF89a-a"),("00000002.jpg","GIF89a-b"),("00000003.png","")]{
            std::fs::write(dir.join(f),data).unwrap();
        }
        assert_eq!(scan_completed_pages(&dir,3),1);
        assert!(dir.join("00000001.jpg").exists());
        assert_eq!(repair_scan(&dir,3).unwrap().len(),1);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(),4);
        assert!(!dir.join("00000001.jpg").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn ext_detection() {
        assert_eq!(detect_image_ext(&[0xFF, 0xD8, 0xFF]), Some("jpg"));
        assert_eq!(detect_image_ext(b"\x89PNG\r\n\x1a\n"), Some("png"));
        assert_eq!(detect_image_ext(b"RIFF....WEBPVP8 "), Some("webp"));
        assert_eq!(detect_image_ext(&[1, 2, 3]), None);
        assert_eq!(detect_image_ext(b"<html><body>error</body></html>"), None);
    }
}

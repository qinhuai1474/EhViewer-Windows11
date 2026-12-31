//! Read only the two v0.2.5 localStorage keys. Never open WebView2 or modify its profile.
use crate::panel::Panel;
use std::{collections::BTreeSet, fs, path::Path};

pub fn record(items: &mut Vec<String>, text: &str) -> bool {
    let q = text.trim();
    if q.is_empty() || q.contains("://") || items.first().is_some_and(|s| s == q) {
        return false;
    }
    let limit = items.len().max(20);
    items.retain(|s| s != q);
    items.insert(0, q.to_owned());
    items.truncate(limit);
    true
}

pub fn migrate(panel: &mut Panel, prefs: &Path) {
    let Some(local) = std::env::var_os("LOCALAPPDATA") else {
        return;
    };
    let dir =
        Path::new(&local).join("com.ehviewer.windows11/EBWebView/Default/Local Storage/leveldb");
    import_once(panel, prefs, &dir);
}

fn import_once(panel: &mut Panel, prefs: &Path, dir: &Path) {
    let marker = prefs.with_file_name("history-v025.done");
    if marker.exists() {
        return;
    }
    let Some((old, sort)) = read(dir) else {
        return;
    };
    if prefs.with_file_name("history.bin").exists() && panel.history.is_empty() {
        return;
    }
    if panel.history.is_empty() {
        panel.alphabetical = sort
    }
    for text in old {
        let q = text.trim();
        if !q.is_empty() && !q.contains("://") && !panel.history.iter().any(|t| t == q) {
            panel.history.push(q.to_owned());
        }
    }
    if !panel.history.is_empty() && !panel.persist_history(prefs) {
        return;
    }
    let _ = fs::write(marker, b"1");
}

fn take<'a>(s: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (a, b) = s.split_at_checked(n)?;
    *s = b;
    Some(a)
}
fn byte(s: &mut &[u8]) -> Option<u8> {
    Some(take(s, 1)?[0])
}
fn word(s: &mut &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(take(s, 4)?.try_into().ok()?))
}
fn var(s: &mut &[u8]) -> Option<usize> {
    let mut value = 0;
    for shift in (0..63).step_by(7) {
        let b = byte(s)?;
        value |= usize::from(b & 127) << shift;
        if b < 128 {
            return Some(value);
        }
    }
    None
}
fn field<'a>(s: &mut &'a [u8]) -> Option<&'a [u8]> {
    let n = var(s)?;
    take(s, n)
}
fn load(path: &Path) -> Option<Vec<u8>> {
    let m = path.symlink_metadata().ok()?;
    if !m.is_file() || m.len() > 16 * 1024 * 1024 {
        return None;
    }
    fs::read(path).ok()
}

// LevelDB uses masked CRC32C for physical log records and table blocks.
fn crc(bytes: impl Iterator<Item = u8>) -> u32 {
    let mut n = !0u32;
    for b in bytes {
        n ^= u32::from(b);
        for _ in 0..8 {
            n = (n >> 1) ^ ((0u32.wrapping_sub(n & 1)) & 0x82f63b78)
        }
    }
    (!n).rotate_right(15).wrapping_add(0xa282ead8)
}
fn log(data: &[u8], mut visit: impl FnMut(&[u8]) -> Option<()>) -> Option<()> {
    let mut buf = Vec::new();
    for mut block in data.chunks(32768) {
        while block.len() >= 7 {
            let checksum = word(&mut block)?;
            let n = u16::from_le_bytes(take(&mut block, 2)?.try_into().ok()?) as usize;
            let kind = byte(&mut block)?;
            if kind == 0 && n == 0 {
                break;
            }
            let body = take(&mut block, n)?;
            if crc(std::iter::once(kind).chain(body.iter().copied())) != checksum {
                return None;
            }
            match kind {
                1 => visit(body)?,
                2 => buf = body.to_vec(),
                3 | 4 => {
                    buf.extend_from_slice(body);
                    if kind == 4 {
                        visit(&buf)?;
                        buf.clear()
                    }
                }
                _ => return None,
            }
        }
    }
    buf.is_empty().then_some(())
}

// Raw Snappy blocks. Bound decompression and allow overlapping back-references.
fn unpack(mut s: &[u8]) -> Option<Vec<u8>> {
    let len = var(&mut s)?;
    if len > 4 * 1024 * 1024 {
        return None;
    }
    let mut out = Vec::with_capacity(len);
    while !s.is_empty() {
        let tag = usize::from(byte(&mut s)?);
        let mut n = tag >> 2;
        if tag & 3 == 0 {
            if n >= 60 {
                let mut v = [0; 4];
                v[..n - 59].copy_from_slice(take(&mut s, n - 59)?);
                n = u32::from_le_bytes(v) as usize;
            }
            if n >= len - out.len() {
                return None;
            }
            out.extend_from_slice(take(&mut s, n + 1)?);
        } else {
            let (n, d) = match tag & 3 {
                1 => (4 + (n & 7), ((tag & 224) << 3) + usize::from(byte(&mut s)?)),
                2 => (
                    n + 1,
                    u16::from_le_bytes(take(&mut s, 2)?.try_into().ok()?) as usize,
                ),
                _ => (n + 1, word(&mut s)? as usize),
            };
            if d == 0 || d > out.len() || n > len - out.len() {
                return None;
            }
            for _ in 0..n {
                out.push(out[out.len() - d])
            }
        }
    }
    (len == out.len()).then_some(out)
}
fn block(
    file: &[u8],
    mut handle: &[u8],
    mut visit: impl FnMut(&[u8], &[u8]) -> Option<()>,
) -> Option<()> {
    let mut s = file.get(var(&mut handle)?..)?;
    let raw = take(&mut s, var(&mut handle)?)?;
    let kind = byte(&mut s)?;
    if word(&mut s)? != crc(raw.iter().copied().chain([kind])) {
        return None;
    }
    let buf;
    let data = match kind {
        0 => raw,
        1 => {
            buf = unpack(raw)?;
            &buf
        }
        _ => return None,
    };
    let end = data.len().checked_sub(4)?;
    let count = u32::from_le_bytes(data[end..].try_into().ok()?) as usize;
    let mut body = &data[..end.checked_sub(count * 4)?];
    let mut key = Vec::new();
    while !body.is_empty() {
        let shared = var(&mut body)?;
        let extra = var(&mut body)?;
        let n = var(&mut body)?;
        if shared > key.len() || shared + extra > 65536 {
            return None;
        }
        key.truncate(shared);
        key.extend_from_slice(take(&mut body, extra)?);
        visit(&key, take(&mut body, n)?)?;
    }
    Some(())
}

#[derive(Default)]
struct Values([(u64, Option<String>); 2]);
impl Values {
    fn put(&mut self, seq: u64, key: &[u8], value: Option<&[u8]>) -> Option<()> {
        let Some(k) = key
            .strip_prefix(b"_http://tauri.localhost\0\x01")
            .or_else(|| key.strip_prefix(b"_https://tauri.localhost\0\x01"))
        else {
            return Some(());
        };
        let slot = match k {
            b"ehviewer.search.history" => 0,
            b"ehviewer.search.history.order" => 1,
            _ => return Some(()),
        };
        if seq >= self.0[slot].0 {
            let text = match value {
                None => None,
                Some([1, b @ ..]) => Some(b.iter().map(|&x| char::from(x)).collect()),
                Some([0, b @ ..]) if b.len() % 2 == 0 => Some(
                    String::from_utf16(
                        &b.chunks_exact(2)
                            .map(|p| u16::from_le_bytes([p[0], p[1]]))
                            .collect::<Vec<_>>(),
                    )
                    .ok()?,
                ),
                _ => return None,
            };
            self.0[slot] = (seq, text);
        }
        Some(())
    }
    fn batch(&mut self, mut s: &[u8]) -> Option<()> {
        let seq = u64::from_le_bytes(take(&mut s, 8)?.try_into().ok()?);
        for i in 0..word(&mut s)? {
            let kind = byte(&mut s)?;
            let k = field(&mut s)?;
            let v = match kind {
                0 => None,
                1 => Some(field(&mut s)?),
                _ => return None,
            };
            self.put(seq.checked_add(i.into())?, k, v)?;
        }
        s.is_empty().then_some(())
    }
    fn table(&mut self, file: &[u8]) -> Option<()> {
        let mut footer = &file[file.len().checked_sub(48)?..];
        var(&mut footer)?;
        var(&mut footer)?;
        block(file, footer, |_, handle| {
            block(file, handle, |key, value| {
                let (key, tag) = key.split_at_checked(key.len().checked_sub(8)?)?;
                let n = u64::from_le_bytes(tag.try_into().ok()?);
                self.put(n >> 8, key, (n & 255 == 1).then_some(value))
            })
        })
    }
}

fn read(dir: &Path) -> Option<(Vec<String>, bool)> {
    let current = fs::read_to_string(dir.join("CURRENT")).ok()?;
    let name = current.trim();
    name.strip_prefix("MANIFEST-")?.parse::<u64>().ok()?;
    let mut tables = BTreeSet::new();
    let (mut active, mut prev) = (0, 0);
    log(&load(&dir.join(name))?, |mut s| {
        while !s.is_empty() {
            match var(&mut s)? {
                1 => {
                    field(&mut s)?;
                }
                2 => active = var(&mut s)?,
                3 | 4 => {
                    var(&mut s)?;
                }
                5 => {
                    var(&mut s)?;
                    field(&mut s)?;
                }
                6 => {
                    var(&mut s)?;
                    tables.remove(&var(&mut s)?);
                }
                7 => {
                    var(&mut s)?;
                    tables.insert(var(&mut s)?);
                    var(&mut s)?;
                    field(&mut s)?;
                    field(&mut s)?;
                }
                9 => prev = var(&mut s)?,
                _ => return None,
            }
        }
        Some(())
    })?;
    let mut values = Values::default();
    for id in tables {
        values.table(&load(&dir.join(format!("{id:06}.ldb")))?)?;
    }
    for entry in fs::read_dir(dir).ok()? {
        let p = entry.ok()?.path();
        if p.extension().is_some_and(|e| e == "log") {
            let id = p.file_stem()?.to_str()?.parse::<usize>().ok()?;
            if id >= active || id == prev {
                log(&load(&p)?, |s| values.batch(s))?
            }
        }
    }
    let [(_, list), (_, sort)] = values.0;
    Some((
        serde_json::from_str(list.as_deref()?).ok()?,
        sort.as_deref() == Some("name"),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn enter_deduplicates_and_excludes_links() {
        let mut h = vec!["One".into(), "Old Name".into()];
        assert!(!record(&mut h, "  "));
        assert!(!record(&mut h, "https://example.invalid/"));
        assert!(record(&mut h, " Old Name "));
        assert_eq!(h, ["Old Name", "One"]);
        assert!(!record(&mut h, "Old Name"));
    }

    #[test]
    fn legacy_storage_uses_latest_value_and_tombstones() {
        let mut v = Values::default();
        let k = b"_http://tauri.localhost\0\x01ehviewer.search.history";
        let text = r#"["示例 Author"]"#;
        let bytes: Vec<u8> = std::iter::once(0)
            .chain(text.encode_utf16().flat_map(u16::to_le_bytes))
            .collect();
        v.put(6, k, Some(&bytes)).unwrap();
        v.put(5, k, Some(b"\x01[]")).unwrap();
        assert_eq!(v.0[0].1.as_deref(), Some(text));
        v.put(7, k, None).unwrap();
        v.put(
            8,
            b"_http://other\0\x01ehviewer.search.history",
            Some(&bytes),
        )
        .unwrap();
        assert_eq!(v.0[0].1, None);
    }

    #[test]
    fn encrypted_migration_merges_once_and_respects_clear() {
        fn physical(body: &[u8]) -> Vec<u8> {
            let mut out = crc(std::iter::once(1).chain(body.iter().copied()))
                .to_le_bytes()
                .to_vec();
            out.extend((body.len() as u16).to_le_bytes());
            out.push(1);
            out.extend(body);
            out
        }
        let d = std::env::temp_dir().join(format!("native-history-{}", std::process::id()));
        fs::create_dir(&d).unwrap();
        let prefs = d.join("reader.json");
        fs::write(d.join("CURRENT"), b"MANIFEST-000001\n").unwrap();
        fs::write(d.join("MANIFEST-000001"), physical(&[2, 2])).unwrap();
        let mut batch = 1u64.to_le_bytes().to_vec();
        batch.extend(1u32.to_le_bytes());
        let k = b"_http://tauri.localhost\0\x01ehviewer.search.history";
        let value = b"\x01[\"Previous\",\"Native\"]";
        batch.extend([1, k.len() as u8]);
        batch.extend(k);
        batch.push(value.len() as u8);
        batch.extend(value);
        fs::write(d.join("000002.log"), physical(&batch)).unwrap();
        let mut p = Panel::default();
        p.history.push("Native".into());
        import_once(&mut p, &prefs, &d);
        let mut loaded = Panel::default();
        loaded.recall(&prefs);
        assert_eq!(loaded.history, ["Native", "Previous"]);
        loaded.history.clear();
        loaded.store_history(&prefs);
        import_once(&mut loaded, &prefs, &d);
        assert!(loaded.history.is_empty());
        fs::remove_dir_all(d).unwrap();
    }
    #[test]
    fn compressed_blocks_and_log_validation() {
        assert_eq!(unpack(&[6, 4, b'a', b'b', 14, 2, 0]).unwrap(), b"ababab");
        assert!(unpack(&[6, 14, 0, 0]).is_none());
        let mut data = crc([1, 4, 5].into_iter()).to_le_bytes().to_vec();
        data.extend([2, 0, 1, 4, 5]);
        assert!(log(&data, |s| (s == [4, 5]).then_some(())).is_some());
        data[8] ^= 1;
        assert!(log(&data, |_| Some(())).is_none());
    }
}

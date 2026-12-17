//! Чтение хвоста лога по байтам (§3.9): Seek с конца, никогда весь файл. Толерантно к усечению; share modes на Windows.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crate::decode::{decode, detect_encoding, Encoding};
use crate::lines::parse_lines;
use crate::LogLine;

pub const TAIL_BYTES: u32 = 65536;
pub const RANGE_BYTES: u32 = 262144;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tail {
    pub size: u64,
    pub start: u64,
    pub end: u64,
    pub lines: Vec<LogLine>,
    pub bytes_read: u32,
    pub encoding_used: Encoding,
    pub truncated_first: bool,
}

pub struct TailRequest<'a> {
    pub path: &'a Path,
    pub bytes: u32,
    pub before: Option<u64>,
    pub filter_out: &'a [String],
    pub encoding: Encoding,
}

pub struct RangeRequest<'a> {
    pub path: &'a Path,
    pub from: u64,
    pub max_bytes: u32,
    pub filter_out: &'a [String],
    pub encoding: Encoding,
}

#[cfg(windows)]
fn open_shared(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE
    std::fs::OpenOptions::new().read(true).share_mode(0x1 | 0x2 | 0x4).open(path)
}

#[cfg(not(windows))]
fn open_shared(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

fn read_between(file: &mut File, start: u64, end: u64) -> std::io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(start))?;
    let want = (end - start) as usize;
    let mut buf = vec![0u8; want];
    let mut filled = 0;
    while filled < want {
        match file.read(&mut buf[filled..]) {
            Ok(0) => break, // EOF (файл усечён между stat и чтением)
            Ok(n) => filled += n,
            Err(ref e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    buf.truncate(filled);
    Ok(buf)
}

/// Отбросить неполную первую строку (всё до первого `\n` включительно). Возвращает новое смещение начала.
fn drop_first_partial(buf: &[u8], start: u64) -> (usize, u64) {
    if let Some(pos) = memchr::memchr(b'\n', buf) {
        (pos + 1, start + pos as u64 + 1)
    } else {
        (buf.len(), start + buf.len() as u64)
    }
}

/// Отбросить неполную последнюю строку (нет завершающего `\n`). Возвращает новый конец (байтовый).
fn drop_last_partial(buf: &[u8], end: u64) -> (usize, u64) {
    if buf.last() == Some(&b'\n') {
        (buf.len(), end)
    } else if let Some(pos) = memchr::memrchr(b'\n', buf) {
        (pos + 1, end - (buf.len() - pos - 1) as u64)
    } else {
        (0, end - buf.len() as u64)
    }
}

fn decide_encoding(fixed: Encoding, bytes: &[u8]) -> Encoding {
    match fixed {
        Encoding::Undecided => detect_encoding(bytes),
        e => e,
    }
}

/// Хвост `[start, end)` — последние `bytes` до `before ?? len`, без неполной первой строки.
/// При `before == None` неполная последняя строка не отдаётся (PRAC3-6).
pub fn read_tail(req: &TailRequest) -> std::io::Result<Tail> {
    let mut file = open_shared(req.path)?;
    let size = file.metadata()?.len();
    let end0 = req.before.unwrap_or(size).min(size);
    let start0 = end0.saturating_sub(req.bytes as u64);
    let mut buf = read_between(&mut file, start0, end0)?;
    let actual_end = start0 + buf.len() as u64;

    let mut start = start0;
    let mut truncated_first = false;
    if start0 > 0 {
        let (cut, new_start) = drop_first_partial(&buf, start0);
        buf.drain(..cut);
        start = new_start;
        truncated_first = true;
    }
    let mut end = actual_end;
    if req.before.is_none() {
        let (keep, new_end) = drop_last_partial(&buf, actual_end);
        buf.truncate(keep);
        end = new_end;
    }
    let encoding_used = decide_encoding(req.encoding, &buf);
    let text = decode(&buf, encoding_used);
    let lines = parse_lines(&text, req.filter_out);
    Ok(Tail { size, start, end, lines, bytes_read: buf.len() as u32, encoding_used, truncated_first })
}

/// Инкрементальное дочитывание от `from`. Если отставание ≤ `max_bytes` — `[from, len)`; иначе ХВОСТ (разрыв, `start > from`).
pub fn read_range(req: &RangeRequest) -> std::io::Result<Tail> {
    let mut file = open_shared(req.path)?;
    let size = file.metadata()?.len();
    if size < req.from {
        // ротация — читаем хвост как при открытии.
        return read_tail(&TailRequest { path: req.path, bytes: req.max_bytes, before: None, filter_out: req.filter_out, encoding: req.encoding });
    }
    let behind = size - req.from;
    if behind <= req.max_bytes as u64 {
        let mut buf = read_between(&mut file, req.from, size)?;
        let actual_end = req.from + buf.len() as u64;
        let (keep, end) = drop_last_partial(&buf, actual_end);
        buf.truncate(keep);
        let encoding_used = decide_encoding(req.encoding, &buf);
        let text = decode(&buf, encoding_used);
        let lines = parse_lines(&text, req.filter_out);
        Ok(Tail { size, start: req.from, end, lines, bytes_read: buf.len() as u32, encoding_used, truncated_first: false })
    } else {
        // отстали больше лимита — хвост с разрывом.
        let start0 = size - req.max_bytes as u64;
        let mut buf = read_between(&mut file, start0, size)?;
        let (cut, start) = drop_first_partial(&buf, start0);
        buf.drain(..cut);
        let actual_end = size;
        let (keep, end) = drop_last_partial(&buf, actual_end);
        buf.truncate(keep);
        let encoding_used = decide_encoding(req.encoding, &buf);
        let text = decode(&buf, encoding_used);
        let lines = parse_lines(&text, req.filter_out);
        Ok(Tail { size, start, end, lines, bytes_read: buf.len() as u32, encoding_used, truncated_first: true })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::time::Instant;

    fn tmp(content: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("test.log");
        std::fs::write(&p, content).unwrap();
        (dir, p)
    }

    fn tail(p: &Path, bytes: u32) -> Tail {
        read_tail(&TailRequest { path: p, bytes, before: None, filter_out: &[], encoding: Encoding::Undecided }).unwrap()
    }

    #[test]
    fn drops_incomplete_first_and_last() {
        let (_d, p) = tmp(b"line one\nline two\nline three\npartial-no-newline");
        let t = read_tail(&TailRequest { path: &p, bytes: 20, before: None, filter_out: &[], encoding: Encoding::Undecided }).unwrap();
        // 20 байт с конца попадают в середину; первая неполная и последняя неполная отброшены.
        assert!(t.truncated_first);
        assert!(t.lines.iter().all(|l| l.text != "partial-no-newline"));
    }

    #[test]
    fn full_small_file() {
        let (_d, p) = tmp(b"a\nb\nc\n");
        let t = tail(&p, 65536);
        assert_eq!(t.lines.len(), 3);
        assert!(!t.truncated_first);
        assert_eq!(t.start, 0);
    }

    #[test]
    fn before_reads_earlier_chunk() {
        let mut content = Vec::new();
        for i in 0..1000 {
            content.extend_from_slice(format!("line {i}\n").as_bytes());
        }
        let (_d, p) = tmp(&content);
        let first = tail(&p, 200);
        let earlier = read_tail(&TailRequest { path: &p, bytes: 200, before: Some(first.start), filter_out: &[], encoding: Encoding::Undecided }).unwrap();
        assert!(earlier.end <= first.start);
        assert!(!earlier.lines.is_empty());
    }

    fn large_log_fixture() -> (tempfile::TempDir, std::path::PathBuf, u64) {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("syslog.log");
        let mut f = std::fs::File::create(&p).unwrap();
        let size = 1_500_000_000u64;
        f.set_len(size).unwrap();
        f.seek(SeekFrom::End(-40)).unwrap();
        f.write_all(b"\n2026-09-05 ERROR tail marker line\n").unwrap();
        drop(f);
        (dir, p, size)
    }

    #[test]
    fn large_log_reads_only_the_requested_tail() {
        let (_dir, p, size) = large_log_fixture();
        let t = tail(&p, 65536);
        assert_eq!(t.size, size);
        assert!(t.bytes_read <= 65536, "прочитано {} байт", t.bytes_read);
        assert!(t.lines.iter().any(|l| l.text.contains("tail marker")));
    }

    // From src-tauri: cargo test -p pc-tail --release benchmark_large_log_tail -- --ignored --nocapture
    #[test]
    #[ignore = "manual performance benchmark; wall time depends on the machine"]
    fn benchmark_large_log_tail() {
        let (_dir, p, _size) = large_log_fixture();
        let start = Instant::now();
        std::hint::black_box(tail(&p, 65536));
        let first = start.elapsed();
        let mut repeated = [std::time::Duration::ZERO; 11];
        for sample in &mut repeated {
            let start = Instant::now();
            std::hint::black_box(tail(&p, 65536));
            *sample = start.elapsed();
        }
        repeated.sort_unstable();
        println!(
            "64 KiB tail of a 1.5 GB log: first read {:.3} ms; median of {} repeats {:.3} ms",
            first.as_secs_f64() * 1000.0,
            repeated.len(),
            repeated[repeated.len() / 2].as_secs_f64() * 1000.0,
        );
    }

    #[test]
    fn read_range_incremental_and_gap() {
        let mut content = Vec::new();
        for i in 0..100 {
            content.extend_from_slice(format!("line {i}\n").as_bytes());
        }
        let (_d, p) = tmp(&content);
        let from = content.len() as u64;
        // Дописали немного.
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"new-a\nnew-b\n").unwrap();
        drop(f);
        let r = read_range(&RangeRequest { path: &p, from, max_bytes: 262144, filter_out: &[], encoding: Encoding::Undecided }).unwrap();
        assert_eq!(r.start, from, "примыкает");
        assert!(r.lines.iter().any(|l| l.text == "new-a"));
        // Разрыв: from далеко позади, рост больше лимита.
        let r2 = read_range(&RangeRequest { path: &p, from: 0, max_bytes: 32, filter_out: &[], encoding: Encoding::Undecided }).unwrap();
        assert!(r2.start > 0, "хвост с разрывом");
        assert!(r2.truncated_first);
    }

    #[test]
    fn rotation_when_file_shrank() {
        let (_d, p) = tmp(b"aaaa\nbbbb\ncccc\n");
        let r = read_range(&RangeRequest { path: &p, from: 100_000, max_bytes: 262144, filter_out: &[], encoding: Encoding::Undecided }).unwrap();
        // from > size → ротация → читаем хвост с нуля.
        assert_eq!(r.start, 0);
        assert_eq!(r.lines.len(), 3);
    }
}

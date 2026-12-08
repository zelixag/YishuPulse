//! 文件落盘提醒：有较大的新文件写入 C 盘用户目录时，弹卡片提示可以保存到 D 盘。
//!
//! 说明：Windows 没有安全的“保存前拦截”用户态接口；这里用低频轮询检测刚写入/正在变大的
//! 文件（默认 ≥100MB），在写入后几秒内提醒。只读元数据，不修改文件。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use tauri::AppHandle;

use crate::conversation;

const ALERT_BYTES: u64 = 100 * 1024 * 1024;
const SCAN_SECS: u64 = 15;
const ALERT_COOLDOWN: Duration = Duration::from_secs(30 * 60);
const MAX_DEPTH: usize = 2;
const MAX_ENTRIES: usize = 20_000;

fn format_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} GB", bytes as f64 / 1_073_741_824.0)
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

fn is_reparse(path: &Path) -> bool {
    let Ok(md) = fs::symlink_metadata(path) else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    md.file_type().is_symlink()
}

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// 只观察用户可见目录；已经是 junction 的目录（比如已搬到 D 的下载/桌面）跳过，
/// 因为文件实际已经在 D 盘。
fn watch_roots() -> Vec<(PathBuf, usize)> {
    let home = home_dir();
    let mut roots = vec![(home.clone(), 0)];
    for name in ["Downloads", "Desktop", "Documents", "Videos", "Pictures"] {
        let path = home.join(name);
        if path.is_dir() && !is_reparse(&path) {
            roots.push((path, MAX_DEPTH));
        }
    }
    roots
}

fn scan_dir(
    dir: &Path,
    depth_left: usize,
    min_bytes: u64,
    out: &mut HashMap<PathBuf, u64>,
    entries: &mut usize,
) {
    if *entries >= MAX_ENTRIES {
        return;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        if *entries >= MAX_ENTRIES {
            return;
        }
        *entries += 1;
        let path = entry.path();
        let Ok(md) = fs::symlink_metadata(&path) else {
            continue;
        };
        if is_reparse(&path) {
            continue;
        }
        if md.is_file() {
            if md.len() >= min_bytes {
                out.insert(path, md.len());
            }
        } else if md.is_dir() && depth_left > 0 {
            scan_dir(&path, depth_left - 1, min_bytes, out, entries);
        }
    }
}

fn scan_roots() -> HashMap<PathBuf, u64> {
    let mut out = HashMap::new();
    for (root, depth) in watch_roots() {
        let mut entries = 0usize;
        scan_dir(&root, depth, ALERT_BYTES, &mut out, &mut entries);
    }
    out
}

fn notify(app: &AppHandle, path: &Path, size: u64) {
    let path_text = path.to_string_lossy().to_string();
    let message = format!(
        "检测到 {} 刚写入 C 盘（{}）。如果这是下载/保存的文件，建议放到 D 盘：说「哪些能搬到D盘」或托盘「搬到 D 盘」。",
        path_text,
        format_size(size)
    );
    conversation::log("提示", &message);
    crate::logging::log(&format!("file-watch: {message}"));
    crate::show_card_message(app, &path_text, size);
}

pub(crate) fn start(app: AppHandle) {
    std::thread::spawn(move || {
        // 等应用和卡片初始化完成
        std::thread::sleep(Duration::from_secs(20));
        let mut previous: HashMap<PathBuf, u64> = HashMap::new();
        let mut first = true;
        let mut last_alert: HashMap<PathBuf, Instant> = HashMap::new();
        loop {
            let current = scan_roots();
            if !first {
                for (path, size) in &current {
                    let old = previous.get(path).copied().unwrap_or(0);
                    let crossed = *size >= ALERT_BYTES
                        && (old < ALERT_BYTES || size.saturating_sub(old) >= ALERT_BYTES);
                    if !crossed {
                        continue;
                    }
                    let now = Instant::now();
                    let allowed = last_alert
                        .get(path)
                        .map(|last| now.duration_since(*last) >= ALERT_COOLDOWN)
                        .unwrap_or(true);
                    if allowed {
                        last_alert.insert(path.clone(), now);
                        notify(&app, path, *size);
                    }
                }
            }
            previous = current;
            first = false;
            std::thread::sleep(Duration::from_secs(SCAN_SECS));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yishu-watch-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn finds_large_files_up_to_depth() {
        let root = temp_root("depth");
        fs::write(root.join("big.bin"), vec![0u8; 11]).unwrap();
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/also.bin"), vec![0u8; 11]).unwrap();
        fs::write(root.join("small.bin"), vec![0u8; 5]).unwrap();
        let mut out = HashMap::new();
        let mut entries = 0;
        scan_dir(&root, 1, 10, &mut out, &mut entries);
        assert_eq!(out.len(), 2);
        assert!(out.keys().any(|p| p.ends_with("big.bin")));
        assert!(out.keys().any(|p| p.ends_with("also.bin")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn crossing_threshold_is_detected() {
        // 模拟上一轮 90MB、这一轮 110MB 的新文件：跨过阈值要提示。
        let old = 90 * 1024 * 1024u64;
        let new = 110 * 1024 * 1024u64;
        assert!(new >= ALERT_BYTES && (old < ALERT_BYTES || new - old >= ALERT_BYTES));
        // 已经超过阈值且只增长 10MB，不重复触发。
        let old = 200 * 1024 * 1024u64;
        let new = 210 * 1024 * 1024u64;
        assert!(!(new >= ALERT_BYTES && (old < ALERT_BYTES || new - old >= ALERT_BYTES)));
    }
}

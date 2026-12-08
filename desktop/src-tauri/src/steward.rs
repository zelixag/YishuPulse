//! C 盘管家 V1：扫描旧临时文件 → 预览 → 隔离 → 撤销。
//!
//! 安全边界：
//! - 只允许 %TEMP% / %LOCALAPPDATA%\Temp / %WINDIR%\Temp 下的普通文件
//! - 只处理修改时间早于 7 天的文件
//! - 只移动，不永久删除；隔离区在 data_root/quarantine/<timestamp>/
//! - 每次移动写 manifest，支持撤销；失败文件只报告，不强行删除
//!
//! 设计见 docs/c-drive-steward.md。

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::{logging, paths};

const OLDER_THAN_SECS: u64 = 7 * 24 * 3600;
const MAX_ENTRIES: usize = 50_000;
const MAX_CANDIDATES: usize = 500;
const LARGE_FILE_BYTES: u64 = 100 * 1024 * 1024;
const MAX_LARGE_CANDIDATES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LargeFilePlan {
    pub summary: String,
    pub candidates: Vec<StewardCandidate>,
    pub total_files: usize,
    pub total_bytes: u64,
    pub threshold_mb: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StewardCandidate {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: u64,
    pub root: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StewardPlan {
    pub summary: String,
    pub candidates: Vec<StewardCandidate>,
    pub total_files: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Serialize)]
pub struct StewardResult {
    pub summary: String,
    pub moved: usize,
    pub failed: usize,
    pub quarantine_dir: String,
    pub manifest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ManifestEntry {
    original: String,
    quarantined: String,
    name: String,
    size: u64,
    root: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    created: u64,
    files: Vec<ManifestEntry>,
}

#[derive(Debug, Clone)]
struct ScanRoot {
    label: String,
    path: PathBuf,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.2} GB", bytes as f64 / 1_073_741_824.0)
    } else if bytes >= 1_048_576 {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0)
    } else {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    }
}

fn dedupe_roots(candidates: Vec<ScanRoot>) -> Vec<ScanRoot> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for root in candidates {
        if !root.path.is_dir() {
            continue;
        }
        let key = fs::canonicalize(&root.path)
            .unwrap_or_else(|_| root.path.clone())
            .to_string_lossy()
            .to_lowercase();
        if seen.insert(key) {
            out.push(root);
        }
    }
    out
}

fn env_roots() -> Vec<ScanRoot> {
    let mut roots = Vec::new();
    if let Some(temp) = std::env::var_os("TEMP") {
        roots.push(ScanRoot {
            label: "TEMP".into(),
            path: PathBuf::from(temp),
        });
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(ScanRoot {
            label: "LocalAppData Temp".into(),
            path: PathBuf::from(local).join("Temp"),
        });
    }
    if let Some(windir) = std::env::var_os("WINDIR") {
        roots.push(ScanRoot {
            label: "Windows Temp".into(),
            path: PathBuf::from(windir).join("Temp"),
        });
    }
    dedupe_roots(roots)
}

fn large_file_roots() -> Vec<ScanRoot> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    let roots = [
        ("Downloads", home.join("Downloads")),
        ("Desktop", home.join("Desktop")),
        ("Documents", home.join("Documents")),
        ("Videos", home.join("Videos")),
        ("Pictures", home.join("Pictures")),
    ]
    .into_iter()
    .map(|(label, path)| ScanRoot {
        label: label.into(),
        path,
    })
    .collect();
    dedupe_roots(roots)
}

fn scan_large_dir(
    dir: &Path,
    root: &str,
    threshold: u64,
    entries_seen: &mut usize,
    out: &mut Vec<StewardCandidate>,
) {
    if *entries_seen >= MAX_ENTRIES || out.len() >= MAX_LARGE_CANDIDATES {
        return;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        if *entries_seen >= MAX_ENTRIES || out.len() >= MAX_LARGE_CANDIDATES {
            return;
        }
        *entries_seen += 1;
        let path = entry.path();
        let Ok(md) = fs::symlink_metadata(&path) else {
            continue;
        };
        if md.file_type().is_symlink() {
            continue;
        }
        if md.is_dir() {
            scan_large_dir(&path, root, threshold, entries_seen, out);
            continue;
        }
        if !md.is_file() || md.len() < threshold {
            continue;
        }
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        out.push(StewardCandidate {
            path: path.display().to_string(),
            name,
            size: md.len(),
            modified,
            root: root.to_string(),
        });
    }
}

fn scan_large_with_roots(roots: &[ScanRoot], threshold: u64) -> LargeFilePlan {
    let mut entries_seen = 0usize;
    let mut candidates = Vec::new();
    for root in roots {
        scan_large_dir(
            &root.path,
            &root.label,
            threshold,
            &mut entries_seen,
            &mut candidates,
        );
    }
    candidates.sort_by(|a, b| b.size.cmp(&a.size));
    let total_bytes: u64 = candidates.iter().map(|c| c.size).sum();
    let threshold_mb = threshold / (1024 * 1024);
    let summary = if candidates.is_empty() {
        format!(
            "没有找到 ≥{threshold_mb}MB 的大文件（只扫描下载/桌面/文档/视频/图片）。"
        )
    } else {
        format!(
            "找到 {} 个 ≥{threshold_mb}MB 的文件，共 {}。勾选后隔离，随时撤销。",
            candidates.len(),
            format_size(total_bytes)
        )
    };
    LargeFilePlan {
        summary,
        total_files: candidates.len(),
        total_bytes,
        threshold_mb,
        candidates,
    }
}

fn large_candidates_from_paths(paths: &[String], roots: &[ScanRoot]) -> Vec<StewardCandidate> {
    let mut out = Vec::new();
    for path in paths {
        let path_buf = PathBuf::from(path);
        let Ok(md) = fs::symlink_metadata(&path_buf) else {
            continue;
        };
        if !md.is_file() || md.file_type().is_symlink() {
            continue;
        }
        if !roots.iter().any(|root| is_under(&path_buf, &root.path)) {
            continue;
        }
        let name = path_buf
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.push(StewardCandidate {
            path: path.clone(),
            name,
            size: md.len(),
            modified,
            root: "Large file".into(),
        });
    }
    out.sort_by(|a, b| b.size.cmp(&a.size));
    out
}

// ---------- 磁盘快照：给 AI 的结构化只读证据 ----------

const SNAPSHOT_MAX_ENTRIES: usize = 50_000;
const SNAPSHOT_DEADLINE_SECS: u64 = 20;

#[derive(Debug, Clone)]
struct DirStat {
    label: String,
    bytes: u64,
    files: usize,
    truncated: bool,
}

fn dir_stat_bounded(
    dir: &Path,
    label: &str,
    deadline: Instant,
    top_files: &mut Vec<(u64, String)>,
) -> DirStat {
    let mut stat = DirStat {
        label: label.to_string(),
        bytes: 0,
        files: 0,
        truncated: false,
    };
    fn walk(
        dir: &Path,
        stat: &mut DirStat,
        deadline: Instant,
        entries_seen: &mut usize,
        top_files: &mut Vec<(u64, String)>,
    ) {
        if Instant::now() >= deadline || *entries_seen >= SNAPSHOT_MAX_ENTRIES {
            stat.truncated = true;
            return;
        }
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        for entry in read.flatten() {
            if Instant::now() >= deadline || *entries_seen >= SNAPSHOT_MAX_ENTRIES {
                stat.truncated = true;
                return;
            }
            *entries_seen += 1;
            let path = entry.path();
            let Ok(md) = fs::symlink_metadata(&path) else {
                continue;
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                walk(&path, stat, deadline, entries_seen, top_files);
                continue;
            }
            if !md.is_file() {
                continue;
            }
            stat.bytes += md.len();
            stat.files += 1;
            if md.len() >= 100 * 1024 * 1024 {
                top_files.push((md.len(), path.display().to_string()));
            }
        }
    }
    let mut entries_seen = 0usize;
    walk(dir, &mut stat, deadline, &mut entries_seen, top_files);
    stat
}

fn snapshot_roots() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        out.push(("AppData Local".to_string(), PathBuf::from(&local)));
    }
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        out.push(("Downloads".to_string(), home.join("Downloads")));
    }
    if let Some(roaming) = std::env::var_os("APPDATA") {
        out.push(("AppData Roaming".to_string(), PathBuf::from(&roaming)));
    }
    if let Some(temp) = std::env::var_os("TEMP") {
        out.push(("TEMP".to_string(), PathBuf::from(temp)));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        out.push(("LocalAppData Temp".to_string(), PathBuf::from(&local).join("Temp")));
        out.push(("npm-cache".to_string(), PathBuf::from(&local).join("npm-cache")));
        out.push(("pnpm-store".to_string(), PathBuf::from(&local).join("pnpm").join("store")));
    }
    if let Some(windir) = std::env::var_os("WINDIR") {
        out.push((
            "SoftwareDistribution".to_string(),
            PathBuf::from(windir).join("SoftwareDistribution").join("Download"),
        ));
    }
    // 媒体目录放在后面：AppData/Downloads 更可能是空间大头。
    if let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for (label, sub) in [
            ("Desktop", "Desktop"),
            ("Documents", "Documents"),
            ("Videos", "Videos"),
            ("Pictures", "Pictures"),
        ] {
            out.push((label.to_string(), home.join(sub)));
        }
    }
    let mut seen = HashSet::new();
    out.into_iter()
        .filter(|(_, path)| path.is_dir())
        .filter(|(_, path)| {
            let key = fs::canonicalize(path)
                .unwrap_or_else(|_| path.clone())
                .to_string_lossy()
                .to_lowercase();
            seen.insert(key)
        })
        .collect()
}

fn snapshot_with_roots(roots: &[(String, PathBuf)]) -> String {
    let deadline = Instant::now() + Duration::from_secs(SNAPSHOT_DEADLINE_SECS);
    let mut stats = Vec::new();
    let mut top_files = Vec::new();
    for (label, path) in roots {
        // 每个目录独立限时/独立计数：避免一个大目录把其他目录的预算吃光。
        let dir_deadline = deadline.min(Instant::now() + Duration::from_secs(4));
        stats.push(dir_stat_bounded(
            path,
            label,
            dir_deadline,
            &mut top_files,
        ));
    }
    top_files.sort_by(|a, b| b.0.cmp(&a.0));
    top_files.truncate(8);

    let mut out = String::new();
    if let Some((free, total, used)) = crate::telemetry::disk_stats("C:\\") {
        out.push_str(&format!(
            "C盘：总 {total:.1} GB / 已用 {used:.1} GB / 空闲 {free:.1} GB\n"
        ));
    }
    out.push_str("目录占用（只读扫描；超时/权限不足会标记截断）：\n");
    for stat in &stats {
        let suffix = if stat.truncated { "（截断）" } else { "" };
        out.push_str(&format!(
            "- {}: {} / {} 个文件{}\n",
            stat.label,
            format_size(stat.bytes),
            stat.files,
            suffix
        ));
    }
    if !top_files.is_empty() {
        out.push_str("大文件 ≥100MB（Top 8）：\n");
        for (size, path) in &top_files {
            out.push_str(&format!("- {} ({})\n", path, format_size(*size)));
        }
    }
    out.push_str("说明：SoftwareDistribution/WinSxS 等系统目录可能受权限限制；没有做全盘递归。\n");
    out
}

fn scan_tree_size(root: &Path, deadline: Instant) -> (u64, usize, bool) {
    fn walk(
        dir: &Path,
        deadline: Instant,
        entries: &mut usize,
        bytes: &mut u64,
        files: &mut usize,
        truncated: &mut bool,
    ) {
        if Instant::now() >= deadline || *entries >= 2_000_000 {
            *truncated = true;
            return;
        }
        let Ok(read) = fs::read_dir(dir) else {
            return;
        };
        for entry in read.flatten() {
            if Instant::now() >= deadline || *entries >= 2_000_000 {
                *truncated = true;
                return;
            }
            *entries += 1;
            let path = entry.path();
            let Ok(md) = fs::symlink_metadata(&path) else {
                continue;
            };
            if md.file_type().is_symlink() {
                continue;
            }
            if md.is_dir() {
                walk(&path, deadline, entries, bytes, files, truncated);
            } else if md.is_file() {
                *bytes += md.len();
                *files += 1;
            }
        }
    }
    let mut bytes = 0u64;
    let mut files = 0usize;
    let mut entries = 0usize;
    let mut truncated = false;
    walk(root, deadline, &mut entries, &mut bytes, &mut files, &mut truncated);
    (bytes, files, truncated)
}

/// 深度全盘扫描：只读，覆盖 C 盘一级大头目录；每个目录最多 90 秒，并行。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskSample {
    ts: u64,
    free_gb: f64,
    total_gb: f64,
    used_gb: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ScanMemory {
    ts: u64,
    free_gb: f64,
    total_gb: f64,
    used_gb: f64,
    dirs: Vec<(String, u64)>,
    temp_bytes: u64,
    temp_files: usize,
    large_bytes: u64,
}

fn history_path(data_root: &Path) -> PathBuf {
    data_root.join("logs").join("disk-history.json")
}

fn scan_memory_path(data_root: &Path) -> PathBuf {
    data_root.join("logs").join("disk-scan-memory.json")
}

fn read_json_file<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}

fn write_json_file<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_vec_pretty(value) {
        let _ = fs::write(path, json);
    }
}

fn age_text(seconds: u64) -> String {
    if seconds < 3600 {
        format!("{} 分钟前", (seconds / 60).max(1))
    } else if seconds < 86_400 {
        format!("{} 小时前", seconds / 3600)
    } else {
        format!("{} 天前", seconds / 86_400)
    }
}

/// 后台轻量采样：每 6 小时记一次 C 盘已用/空闲，供 AI 判断"最近涨了多少"。
pub(crate) fn record_space_sample() {
    let Some((free, total, used)) = crate::telemetry::disk_stats("C:/") else {
        return;
    };
    let data_root = paths::data_root();
    let path = history_path(&data_root);
    let now = now_secs();
    let mut samples: Vec<DiskSample> = read_json_file(&path).unwrap_or_default();
    if samples.last().map(|s| now.saturating_sub(s.ts) < 3600).unwrap_or(false) {
        return;
    }
    samples.push(DiskSample {
        ts: now,
        free_gb: free,
        total_gb: total,
        used_gb: used,
    });
    if samples.len() > 500 {
        let drain = samples.len() - 500;
        samples.drain(0..drain);
    }
    write_json_file(&path, &samples);
}

fn history_summary_text(data_root: &Path, now: u64) -> String {
    let samples: Vec<DiskSample> = read_json_file(&history_path(data_root)).unwrap_or_default();
    let recent: Vec<&DiskSample> = samples
        .iter()
        .filter(|s| now.saturating_sub(s.ts) <= 14 * 86_400)
        .collect();
    if recent.len() < 2 {
        return "空间历史：样本不足（后台每 6 小时记录一次）。".to_string();
    }
    let first = recent.first().unwrap();
    let last = recent.last().unwrap();
    let days = (last.ts.saturating_sub(first.ts) as f64 / 86_400.0).max(0.1);
    let delta = last.used_gb - first.used_gb;
    format!(
        "空间历史：最近 {:.1} 天，C盘已用 {:.1} GB → {:.1} GB（{}{:.1} GB），共 {} 个样本。
",
        days,
        first.used_gb,
        last.used_gb,
        if delta >= 0.0 { "+" } else { "" },
        delta,
        recent.len()
    )
}

fn scan_delta_lines(previous: &ScanMemory, current: &ScanMemory) -> String {
    let mut out = String::new();
    let age = age_text(current.ts.saturating_sub(previous.ts));
    out.push_str(&format!(
        "与上次深度扫描相比（{}）：C盘已用 {:.1} GB → {:.1} GB（{}{:.1} GB）
",
        age,
        previous.used_gb,
        current.used_gb,
        if current.used_gb >= previous.used_gb { "+" } else { "" },
        current.used_gb - previous.used_gb
    ));
    for (label, bytes) in &current.dirs {
        if let Some((_, old)) = previous.dirs.iter().find(|(name, _)| name == label) {
            let delta = *bytes as i64 - *old as i64;
            if delta.abs() > 50 * 1024 * 1024 {
                out.push_str(&format!(
                    "- {}: {} → {}（{}{}）
",
                    label,
                    format_size(*old),
                    format_size(*bytes),
                    if delta >= 0 { "+" } else { "" },
                    format_size(delta.unsigned_abs())
                ));
            }
        }
    }
    out
}

/// 深度快照的子阶段，用于把真实进度报给前端（见 docs/c-drive-progress.md）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SnapshotPhase {
    DiskStats,
    DirSizes,
    Temp,
    Large,
    History,
}

pub(crate) fn deep_disk_snapshot_text() -> String {
    deep_disk_snapshot_text_with_progress(&|_| {})
}

pub(crate) fn deep_disk_snapshot_text_with_progress(report: &dyn Fn(SnapshotPhase)) -> String {
    report(SnapshotPhase::DiskStats);
    let mut roots: Vec<(&'static str, PathBuf)> = vec![
        ("C:/Users", PathBuf::from("C:/Users")),
        ("C:/Windows", PathBuf::from("C:/Windows")),
        ("C:/Program Files", PathBuf::from("C:/Program Files")),
        ("C:/Program Files (x86)", PathBuf::from("C:/Program Files (x86)")),
        ("C:/ProgramData", PathBuf::from("C:/ProgramData")),
        ("C:/$Recycle.Bin", PathBuf::from("C:/$Recycle.Bin")),
    ];
    roots.retain(|(_, path)| path.is_dir());

    let map_snapshot = crate::disk_map::fresh_snapshot(&paths::data_root(), 12 * 3600);
    let using_map = map_snapshot.is_some();
    let mut out = String::new();
    if let Some((free, total, used)) = crate::telemetry::disk_stats("C:/") {
        out.push_str(&format!(
            "C盘：总 {total:.1} GB / 已用 {used:.1} GB / 空闲 {free:.1} GB
"
        ));
    }
    let mut dirs: Vec<(String, u64)> = Vec::new();
    if let Some(snapshot) = &map_snapshot {
        out.push_str("后台目录地图（应用空闲时已扫描，优先使用）：
");
        out.push_str(&crate::disk_map::snapshot_text(snapshot));
        for (label, path) in &roots {
            let key = path.to_string_lossy().replace('\\', "/");
            let bytes = snapshot
                .dirs
                .iter()
                .find(|dir| dir.path == key)
                .map(|dir| dir.bytes)
                .unwrap_or(0);
            dirs.push((label.to_string(), bytes));
        }
        let stale_root = paths::data_root();
        let stale_days = crate::stale::load_days(&stale_root);
        out.push_str(&crate::stale::snapshot_stale_text(
            snapshot,
            stale_days,
            now_secs(),
            Some(&stale_root),
        ));
    } else {
        report(SnapshotPhase::DirSizes);
        out.push_str("深度扫描（只读；每个目录最多 90 秒，超时标记截断；后台地图尚未完成）：
");
        let handles: Vec<(&'static str, std::thread::JoinHandle<(u64, usize, bool)>)> = roots
            .into_iter()
            .map(|(label, path)| {
                let deadline = Instant::now() + Duration::from_secs(90);
                (
                    label,
                    std::thread::spawn(move || scan_tree_size(&path, deadline)),
                )
            })
            .collect();
        for (label, handle) in handles {
            if let Ok((bytes, files, truncated)) = handle.join() {
                dirs.push((label.to_string(), bytes));
                out.push_str(&format!(
                    "- {}: {} / {} 个文件{}
",
                    label,
                    format_size(bytes),
                    files,
                    if truncated { "（截断）" } else { "" }
                ));
            }
        }
    }
    out.push_str("根目录系统文件（如可读）：
");
    for name in ["pagefile.sys", "hiberfil.sys", "swapfile.sys"] {
        let path = PathBuf::from(format!("C:/{name}"));
        if let Ok(md) = fs::symlink_metadata(&path) {
            if md.is_file() {
                out.push_str(&format!("- {}: {}
", name, format_size(md.len())));
            }
        }
    }

    report(SnapshotPhase::Temp);
    let temp = scan_with_roots(&env_roots(), now_secs());
    out.push_str(&format!(
        "7 天前临时文件：{} 个 / {}
",
        temp.total_files,
        format_size(temp.total_bytes)
    ));
    for candidate in temp.candidates.iter().take(8) {
        out.push_str(&format!(
            "- {} ({})  [{}]
",
            candidate.path,
            format_size(candidate.size),
            candidate.root
        ));
    }

    report(SnapshotPhase::Large);
    let large = scan_large_with_roots(&large_file_roots(), LARGE_FILE_BYTES);
    out.push_str("≥100MB 文件（Top 12）：
");
    for candidate in large.candidates.iter().take(12) {
        out.push_str(&format!(
            "- {} ({})  [{}]
",
            candidate.path,
            format_size(candidate.size),
            candidate.root
        ));
    }

    let data_root = paths::data_root();
    if let Some((free, total, used)) = crate::telemetry::disk_stats("C:/") {
        // 地图模式和限时扫描的目录口径不同，不能互相做增量，否则会出现
        // “Users 118GB → 244GB (+126GB)”这种假增长。地图自带增量，直接用。
        if !using_map {
            let current = ScanMemory {
                ts: now_secs(),
                free_gb: free,
                total_gb: total,
                used_gb: used,
                dirs: dirs.clone(),
                temp_bytes: temp.total_bytes,
                temp_files: temp.total_files,
                large_bytes: large.total_bytes,
            };
            if let Some(previous) = read_json_file::<ScanMemory>(&scan_memory_path(&data_root)) {
                out.push_str(&scan_delta_lines(&previous, &current));
            } else {
                out.push_str("历史对比：这是首次深度扫描，已记录基线。
");
            }
            write_json_file(&scan_memory_path(&data_root), &current);
        }
    }
    report(SnapshotPhase::History);
    out.push_str(&history_summary_text(&data_root, now_secs()));
    out
}

pub(crate) fn disk_snapshot_text() -> String {
    snapshot_with_roots(&snapshot_roots())
}

#[tauri::command]
pub async fn disk_snapshot() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(disk_snapshot_text()))
        .await
        .map_err(|e| e.to_string())?
}

fn scan_dir(
    dir: &Path,
    root: &str,
    cutoff: u64,
    entries_seen: &mut usize,
    out: &mut Vec<StewardCandidate>,
) {
    if *entries_seen >= MAX_ENTRIES || out.len() >= MAX_CANDIDATES {
        return;
    }
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        if *entries_seen >= MAX_ENTRIES || out.len() >= MAX_CANDIDATES {
            return;
        }
        *entries_seen += 1;
        let path = entry.path();
        let Ok(md) = fs::symlink_metadata(&path) else {
            continue;
        };
        // 不跟随符号链接 / 目录联接，避免越界
        if md.file_type().is_symlink() {
            continue;
        }
        if md.is_dir() {
            scan_dir(&path, root, cutoff, entries_seen, out);
            continue;
        }
        if !md.is_file() || md.len() == 0 {
            continue;
        }
        let modified = md
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if modified > cutoff {
            continue;
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "file".into());
        out.push(StewardCandidate {
            path: path.display().to_string(),
            name,
            size: md.len(),
            modified,
            root: root.to_string(),
        });
    }
}

fn scan_with_roots(roots: &[ScanRoot], now: u64) -> StewardPlan {
    let cutoff = now.saturating_sub(OLDER_THAN_SECS);
    let mut entries_seen = 0usize;
    let mut candidates = Vec::new();
    for root in roots {
        scan_dir(
            &root.path,
            &root.label,
            cutoff,
            &mut entries_seen,
            &mut candidates,
        );
    }
    candidates.sort_by(|a, b| b.size.cmp(&a.size));
    let total_bytes: u64 = candidates.iter().map(|c| c.size).sum();
    let summary = if candidates.is_empty() {
        "没有找到 7 天前的临时文件，C 盘暂时不需要隔离清理。".to_string()
    } else {
        format!(
            "找到 {} 个 7 天前的临时文件，共 {}。可以隔离到奕舒隔离区，随时撤销。",
            candidates.len(),
            format_size(total_bytes)
        )
    };
    StewardPlan {
        summary,
        total_files: candidates.len(),
        total_bytes,
        candidates,
    }
}

fn is_under(path: &Path, root: &Path) -> bool {
    let Ok(canon_path) = fs::canonicalize(path) else {
        return false;
    };
    let Ok(canon_root) = fs::canonicalize(root) else {
        return false;
    };
    canon_path.starts_with(&canon_root)
}

fn validate_candidate(candidate: &StewardCandidate, roots: &[ScanRoot]) -> Result<PathBuf, String> {
    let path = PathBuf::from(&candidate.path);
    let md = fs::symlink_metadata(&path).map_err(|e| format!("读取失败: {e}"))?;
    if !md.is_file() || md.file_type().is_symlink() {
        return Err("不是普通文件".into());
    }
    if roots.iter().any(|root| is_under(&path, &root.path)) {
        Ok(path)
    } else {
        Err("路径不在允许的临时目录内".into())
    }
}

fn unique_restore_path(original: &Path) -> PathBuf {
    if !original.exists() {
        return original.to_path_buf();
    }
    let parent = original.parent().unwrap_or_else(|| Path::new(""));
    let stem = original
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "file".into());
    let ext = original
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    for index in 1..1000 {
        let candidate = parent.join(format!("{stem} (restored {index}){ext}"));
        if !candidate.exists() {
            return candidate;
        }
    }
    parent.join(format!("{stem} (restored){ext}"))
}

fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("建目录失败: {e}"))?;
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            // 跨卷时 rename 会失败；改为复制 + 删除源文件（仍然是移动语义）
            fs::copy(from, to).map_err(|copy_err| {
                format!("移动失败: rename={rename_err}; copy={copy_err}")
            })?;
            fs::remove_file(from).map_err(|e| format!("复制后删除源文件失败: {e}"))?;
            Ok(())
        }
    }
}

fn append_audit(data_root: &Path, message: &str) {
    let dir = data_root.join("logs");
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("agent-actions.log");
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(&path) {
        use std::io::Write;
        let _ = writeln!(file, "[{}] {message}", now_secs());
    }
}

fn quarantine_with_roots(
    plan: &StewardPlan,
    data_root: &Path,
    roots: &[ScanRoot],
) -> Result<StewardResult, String> {
    let stamp = now_secs();
    let quarantine_root = data_root.join("quarantine").join(stamp.to_string());
    let files_dir = quarantine_root.join("files");
    fs::create_dir_all(&files_dir).map_err(|e| format!("创建隔离区失败: {e}"))?;

    let mut entries = Vec::new();
    let mut failed = 0usize;
    for (index, candidate) in plan.candidates.iter().enumerate() {
        let src = match validate_candidate(candidate, roots) {
            Ok(path) => path,
            Err(e) => {
                logging::log(&format!("steward: 跳过 {}: {e}", candidate.path));
                failed += 1;
                continue;
            }
        };
        let name = Path::new(&candidate.name)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("file-{index}"));
        let dest = files_dir.join(format!("{index}-{name}"));
        match move_file(&src, &dest) {
            Ok(()) => entries.push(ManifestEntry {
                original: src.display().to_string(),
                quarantined: dest.display().to_string(),
                name,
                size: candidate.size,
                root: candidate.root.clone(),
            }),
            Err(e) => {
                logging::log(&format!("steward: 隔离失败 {}: {e}", candidate.path));
                failed += 1;
            }
        }
    }

    let manifest_path = quarantine_root.join("manifest.json");
    let manifest = Manifest {
        created: stamp,
        files: entries,
    };
    let manifest_json =
        serde_json::to_vec_pretty(&manifest).map_err(|e| format!("manifest 序列化失败: {e}"))?;
    fs::write(&manifest_path, manifest_json).map_err(|e| format!("写 manifest 失败: {e}"))?;

    let moved = manifest.files.len();
    let summary = if moved == 0 {
        format!("没有隔离任何文件（失败 {failed} 个，可能被占用或路径不允许）。")
    } else if failed == 0 {
        format!(
            "已隔离 {moved} 个临时文件，共 {}。位置：{}。说「撤销清理」可恢复。",
            format_size(manifest.files.iter().map(|f| f.size).sum()),
            quarantine_root.display()
        )
    } else {
        format!(
            "已隔离 {moved} 个临时文件，{failed} 个失败（可能被占用）。说「撤销清理」可恢复。"
        )
    };
    append_audit(
        data_root,
        &format!(
            "steward: 隔离 moved={moved} failed={failed} dir={}",
            quarantine_root.display()
        ),
    );
    Ok(StewardResult {
        summary,
        moved,
        failed,
        quarantine_dir: quarantine_root.display().to_string(),
        manifest: manifest_path.display().to_string(),
    })
}

fn latest_manifest(data_root: &Path) -> Option<PathBuf> {
    let root = data_root.join("quarantine");
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.join("manifest.json").is_file())
        .collect();
    dirs.sort();
    dirs.pop().map(|dir| dir.join("manifest.json"))
}

#[derive(Debug, Serialize)]
pub struct QuarantineEntryView {
    pub name: String,
    pub size: u64,
    pub original: String,
}

#[derive(Debug, Serialize)]
pub struct QuarantineBatch {
    pub dir: String,
    pub created: u64,
    pub count: usize,
    pub total_bytes: u64,
    pub files: Vec<QuarantineEntryView>,
}

fn list_quarantine_with_root(data_root: &Path) -> Vec<QuarantineBatch> {
    let root = data_root.join("quarantine");
    let Ok(read) = fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut batches = Vec::new();
    for entry in read.flatten() {
        let dir = entry.path();
        let manifest_path = dir.join("manifest.json");
        let Ok(bytes) = fs::read(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_slice::<Manifest>(&bytes) else {
            continue;
        };
        let files: Vec<QuarantineEntryView> = manifest
            .files
            .iter()
            .map(|file| QuarantineEntryView {
                name: file.name.clone(),
                size: file.size,
                original: file.original.clone(),
            })
            .collect();
        batches.push(QuarantineBatch {
            dir: dir.display().to_string(),
            created: manifest.created,
            count: files.len(),
            total_bytes: files.iter().map(|file| file.size).sum(),
            files,
        });
    }
    batches.sort_by(|a, b| b.created.cmp(&a.created));
    batches
}

fn dir_size_and_count(dir: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut count = 0usize;
    let Ok(read) = fs::read_dir(dir) else {
        return (0, 0);
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(md) = fs::symlink_metadata(&path) else {
            continue;
        };
        if md.is_dir() {
            let (saved_bytes, saved_count) = dir_size_and_count(&path);
            bytes += saved_bytes;
            count += saved_count;
        } else if md.is_file() {
            bytes += md.len();
            count += 1;
        }
    }
    (bytes, count)
}

fn empty_quarantine_with_root(data_root: &Path, confirm: &str) -> Result<String, String> {
    if confirm != "清空" {
        return Err("需要二次确认：清空隔离区会永久删除隔离文件".into());
    }
    let root = data_root.join("quarantine");
    let canonical_root = fs::canonicalize(&root).map_err(|e| format!("隔离区不存在: {e}"))?;
    let read = fs::read_dir(&root).map_err(|e| format!("读取隔离区失败: {e}"))?;
    let mut removed_batches = 0usize;
    let mut removed_files = 0usize;
    let mut removed_bytes = 0u64;
    for entry in read.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let Ok(canonical) = fs::canonicalize(&dir) else {
            continue;
        };
        if !canonical.starts_with(&canonical_root) || canonical == canonical_root {
            continue;
        }
        let (bytes, files) = dir_size_and_count(&dir);
        match fs::remove_dir_all(&dir) {
            Ok(()) => {
                removed_batches += 1;
                removed_files += files;
                removed_bytes += bytes;
            }
            Err(e) => logging::log(&format!(
                "steward: 清空隔离区失败 {}: {e}",
                dir.display()
            )),
        }
    }
    append_audit(
        data_root,
        &format!(
            "steward: 清空隔离区 batches={removed_batches} files={removed_files} bytes={removed_bytes}"
        ),
    );
    Ok(if removed_batches == 0 {
        "隔离区已经是空的。".to_string()
    } else {
        format!(
            "已永久清空 {removed_batches} 批隔离记录，{removed_files} 个文件，释放 {}。此操作不可撤销。",
            format_size(removed_bytes)
        )
    })
}

fn undo_with_root(data_root: &Path) -> Result<String, String> {    let manifest_path = latest_manifest(data_root).ok_or("没有可撤销的隔离记录")?;
    let bytes = fs::read(&manifest_path).map_err(|e| format!("读取 manifest 失败: {e}"))?;
    let manifest: Manifest =
        serde_json::from_slice(&bytes).map_err(|e| format!("manifest 解析失败: {e}"))?;

    let mut restored = 0usize;
    let mut failed: Vec<ManifestEntry> = Vec::new();
    for entry in &manifest.files {
        let src = PathBuf::from(&entry.quarantined);
        let original = PathBuf::from(&entry.original);
        if !src.is_file() {
            failed.push((*entry).clone());
            continue;
        }
        let dest = unique_restore_path(&original);
        if let Some(parent) = dest.parent() {
            let _ = fs::create_dir_all(parent);
        }
        match move_file(&src, &dest) {
            Ok(()) => restored += 1,
            Err(e) => {
                logging::log(&format!("steward: 撤销失败 {}: {e}", entry.original));
                failed.push((*entry).clone());
            }
        }
    }

    let quarantine_root = manifest_path.parent().unwrap_or_else(|| Path::new(""));
    if failed.is_empty() {
        let done = quarantine_root.join(format!("manifest.undone.{}.json", now_secs()));
        let _ = fs::rename(&manifest_path, done);
    } else {
        let remaining = Manifest {
            created: manifest.created,
            files: failed.clone(),
        };
        if let Ok(json) = serde_json::to_vec_pretty(&remaining) {
            let _ = fs::write(&manifest_path, json);
        }
    }
    append_audit(
        data_root,
        &format!("steward: 撤销 restored={restored} failed={}", failed.len()),
    );
    Ok(if failed.is_empty() {
        format!("已恢复 {restored} 个文件到原位置。")
    } else {
        format!(
            "已恢复 {restored} 个文件，{} 个失败（可能原路径被占用）。",
            failed.len()
        )
    })
}

// ---------- Tauri commands ----------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupItem {
    pub id: String,
    pub priority: String,
    pub title: String,
    pub size_bytes: u64,
    pub evidence: String,
    pub advice: String,
    pub action: String,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_steps")]
    pub steps: Vec<String>,
}

fn deserialize_steps<'de, D>(deserializer: D) -> Result<Vec<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer).unwrap_or(serde_json::Value::Null);
    let mut steps = Vec::new();
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                if let Some(text) = item.as_str() {
                    let text = text.trim();
                    if !text.is_empty() {
                        steps.push(text.to_string());
                    }
                }
            }
        }
        serde_json::Value::String(text) if !text.trim().is_empty() => {
            steps.push(text.trim().to_string());
        }
        _ => {}
    }
    steps.truncate(4);
    Ok(steps)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CleanupPlan {
    pub summary: String,
    pub items: Vec<CleanupItem>,
}

pub(crate) fn fallback_cleanup_plan() -> CleanupPlan {
    let mut items = Vec::new();
    let temp = scan_with_roots(&env_roots(), now_secs());
    if temp.total_files > 0 {
        items.push(CleanupItem {
            id: "temp".into(),
            priority: "P0".into(),
            title: "清理 7 天前临时文件".into(),
            size_bytes: temp.total_bytes,
            evidence: format!(
                "{} 个文件，{}，来自 TEMP/LocalAppData/Windows Temp",
                temp.total_files,
                format_size(temp.total_bytes)
            ),
            advice: "移动到隔离区，不永久删除；说「撤销清理」可恢复。".into(),
            action: "quarantine_temp".into(),
            paths: Vec::new(),
            steps: Vec::new(),
        });
    }
    let large = scan_large_with_roots(&large_file_roots(), LARGE_FILE_BYTES);
    for (index, candidate) in large.candidates.iter().take(5).enumerate() {
        items.push(CleanupItem {
            id: format!("large-{index}"),
            priority: "P1".into(),
            title: format!("隔离大文件：{}", candidate.name),
            size_bytes: candidate.size,
            evidence: format!("{}（{}）", candidate.path, format_size(candidate.size)),
            advice: "确认不是当前项目/正在使用的文件后勾选；隔离后可恢复。".into(),
            action: "quarantine_files".into(),
            paths: vec![candidate.path.clone()],
            steps: Vec::new(),
        });
    }
    let data_root = paths::data_root();
    if let Some(snapshot) = crate::disk_map::fresh_snapshot(&data_root, 12 * 3600) {
        let days = crate::stale::load_days(&data_root);
        let stale = crate::stale::plan_from_snapshot(&snapshot, days, now_secs(), Some(&data_root));
        items.extend(stale.items.into_iter().take(6));
    }
    if let Ok(md) = fs::symlink_metadata("C:/pagefile.sys") {
        if md.is_file() && md.len() > 0 {
            items.push(CleanupItem {
                id: "pagefile".into(),
                priority: "P2".into(),
                title: "页面文件 pagefile.sys".into(),
                size_bytes: md.len(),
                evidence: format!("C:/pagefile.sys = {}", format_size(md.len())),
                advice: "系统页面文件，不建议直接删除；可在系统属性→虚拟内存里调整大小。".into(),
                action: "advice".into(),
                paths: Vec::new(),
                steps: vec![
                    "打开「系统属性 → 高级 → 性能设置 → 高级 → 虚拟内存」".into(),
                    "取消自动管理后，把分页文件调小或移到其他盘".into(),
                    "需要重启生效；不要直接删除 pagefile.sys".into(),
                ],
            });
        }
    }
    let summary = if items.is_empty() {
        "没有找到可安全清理的项目。".to_string()
    } else {
        format!(
            "找到 {} 项：P0 可安全隔离，P1 需要你确认，P2 仅建议。",
            items.len()
        )
    };
    CleanupPlan { summary, items }
}

#[tauri::command]
pub async fn scan_disk_steward() -> Result<StewardPlan, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let roots = env_roots();
        let plan = scan_with_roots(&roots, now_secs());
        crate::conversation::log("扫描", &plan.summary);
        Ok(plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn quarantine_disk_steward(plan: StewardPlan) -> Result<StewardResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots = env_roots();
        let result = quarantine_with_roots(&plan, &paths::data_root(), &roots)?;
        crate::conversation::log("隔离", &result.summary);
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn scan_large_files() -> Result<LargeFilePlan, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let plan = scan_large_with_roots(&large_file_roots(), LARGE_FILE_BYTES);
        crate::conversation::log("扫描大文件", &plan.summary);
        Ok(plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn quarantine_large_files(files: Vec<String>) -> Result<StewardResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots = large_file_roots();
        let candidates = large_candidates_from_paths(&files, &roots);
        if candidates.is_empty() {
            return Err("没有可隔离的选中文件（可能已移动或不在允许的目录）".into());
        }
        let total_bytes: u64 = candidates.iter().map(|c| c.size).sum();
        let plan = StewardPlan {
            summary: format!(
                "隔离 {} 个大文件，共 {}",
                candidates.len(),
                format_size(total_bytes)
            ),
            total_files: candidates.len(),
            total_bytes,
            candidates,
        };
        let result = quarantine_with_roots(&plan, &paths::data_root(), &roots)?;
        crate::conversation::log("隔离大文件", &result.summary);
        Ok(result)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn list_quarantine() -> Result<Vec<QuarantineBatch>, String> {
    tauri::async_runtime::spawn_blocking(|| Ok(list_quarantine_with_root(&paths::data_root())))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn empty_quarantine(confirm: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let message = empty_quarantine_with_root(&paths::data_root(), &confirm)?;
        crate::conversation::log("清空隔离区", &message);
        Ok(message)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn undo_last_quarantine() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let message = undo_with_root(&paths::data_root())?;
        crate::conversation::log("撤销清理", &message);
        Ok(message)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::FileTimes;
    use std::time::Duration;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "yishu-steward-test-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_old_file(path: &Path, bytes: &[u8], days_old: u64) {
        fs::write(path, bytes).unwrap();
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        let when = SystemTime::now() - Duration::from_secs(days_old * 24 * 3600);
        file.set_times(FileTimes::new().set_modified(when)).unwrap();
    }

    fn root(path: &Path) -> ScanRoot {
        ScanRoot {
            label: "TEST".into(),
            path: path.to_path_buf(),
        }
    }

    #[test]
    fn scan_only_old_files() {
        let dir = temp_dir("scan");
        write_old_file(&dir.join("old.tmp"), b"old", 8);
        fs::write(dir.join("fresh.tmp"), b"fresh").unwrap();
        fs::create_dir(dir.join("sub")).unwrap();
        write_old_file(&dir.join("sub").join("nested.tmp"), b"nested", 9);

        let plan = scan_with_roots(&[root(&dir)], now_secs());
        let names: Vec<&str> = plan.candidates.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"old.tmp"));
        assert!(names.contains(&"nested.tmp"));
        assert!(!names.contains(&"fresh.tmp"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn quarantine_and_undo_restores_content() {
        let dir = temp_dir("quarantine");
        let data = temp_dir("data");
        let src = dir.join("old.tmp");
        write_old_file(&src, b"hello", 8);
        let plan = scan_with_roots(&[root(&dir)], now_secs());
        assert_eq!(plan.total_files, 1);

        let result = quarantine_with_roots(&plan, &data, &[root(&dir)]).unwrap();
        assert_eq!(result.moved, 1);
        assert!(!src.exists());
        assert!(Path::new(&result.manifest).is_file());

        let message = undo_with_root(&data).unwrap();
        assert!(message.contains("已恢复 1"));
        assert_eq!(fs::read(&src).unwrap(), b"hello");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn rejects_file_outside_allowed_root() {
        let dir = temp_dir("outside");
        let other = temp_dir("other");
        let data = temp_dir("data2");
        let src = other.join("secret.txt");
        fs::write(&src, b"secret").unwrap();
        let plan = StewardPlan {
            summary: "x".into(),
            candidates: vec![StewardCandidate {
                path: src.display().to_string(),
                name: "secret.txt".into(),
                size: 6,
                modified: 0,
                root: "FAKE".into(),
            }],
            total_files: 1,
            total_bytes: 6,
        };
        let result = quarantine_with_roots(&plan, &data, &[root(&dir)]).unwrap();
        assert_eq!(result.moved, 0);
        assert_eq!(result.failed, 1);
        assert!(src.exists());
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
        let _ = fs::remove_dir_all(&data);
    }

    #[test]
    fn scan_large_filters_by_threshold() {
        let dir = temp_dir("large-scan");
        fs::write(dir.join("big.bin"), vec![0u8; 4096]).unwrap();
        fs::write(dir.join("small.bin"), vec![0u8; 64]).unwrap();
        let plan = scan_large_with_roots(&[root(&dir)], 1024);
        assert_eq!(plan.total_files, 1);
        assert_eq!(plan.candidates[0].name, "big.bin");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "扫描真实 C 盘，手动运行"]
    fn deep_scan_manual() {
        let text = deep_disk_snapshot_text();
        eprintln!("{text}");
        assert!(text.contains("深度扫描"));
    }

    #[test]
    fn snapshot_reports_directory_sizes() {
        let dir = temp_dir("snapshot");
        let sub = dir.join("sub");
        fs::create_dir(&sub).unwrap();
        fs::write(dir.join("a.bin"), vec![0u8; 2048]).unwrap();
        fs::write(sub.join("b.bin"), vec![0u8; 1024]).unwrap();
        let text = snapshot_with_roots(&[("TEST".to_string(), dir.clone())]);
        assert!(text.contains("TEST:"));
        assert!(text.contains("KB"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn large_quarantine_list_and_empty() {
        let dir = temp_dir("large-q");
        let data = temp_dir("large-data");
        let src = dir.join("big.bin");
        fs::write(&src, vec![1u8; 4096]).unwrap();
        let roots = [root(&dir)];
        let candidates = large_candidates_from_paths(&[src.display().to_string()], &roots);
        let plan = StewardPlan {
            summary: "large".into(),
            total_files: candidates.len(),
            total_bytes: candidates.iter().map(|c| c.size).sum(),
            candidates,
        };
        let result = quarantine_with_roots(&plan, &data, &roots).unwrap();
        assert_eq!(result.moved, 1);
        assert!(!src.exists());

        let batches = list_quarantine_with_root(&data);
        assert_eq!(batches.len(), 1);
        assert_eq!(batches[0].count, 1);

        assert!(empty_quarantine_with_root(&data, "no").is_err());
        let message = empty_quarantine_with_root(&data, "清空").unwrap();
        assert!(message.contains("永久清空"));
        assert!(list_quarantine_with_root(&data).is_empty());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&data);
    }
}

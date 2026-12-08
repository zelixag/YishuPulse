//! 空闲磁盘地图：应用启动后利用用户空闲时间，只读遍历 C 盘元数据，
//! 保存目录占用、Top 大文件和与上次快照的增量。
//!
//! 设计见 docs/idle-disk-map.md。V1 只做元数据（read_dir + symlink_metadata），
//! 不读文件内容；跳过 reparse point；后台线程低优先级、可暂停、可断点续扫。

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::logging;

const MAP_VERSION: u32 = 2;
const MAP_FILE: &str = "disk-map.json";
const STATE_FILE: &str = "disk-map-state.json";
const FULL_RESCAN_SECS: u64 = 12 * 3600;
const FRESH_SECS: u64 = 12 * 3600;
const LARGE_FILE_BYTES: u64 = 50 * 1024 * 1024;
const RECENT_SECS: u64 = 7 * 86_400;
const MIN_DIR_BYTES: u64 = 50 * 1024 * 1024;
const MIN_DELTA_BYTES: i64 = 100 * 1024 * 1024;
const MAX_LARGE_FILES: usize = 200;
const MAX_DIRS: usize = 3000;
const MAX_DELTAS: usize = 20;
const IDLE_START_SECS: u32 = 60;
const IDLE_PAUSE_SECS: u32 = 15;
const BURST_SECS: u64 = 30;
const BURST_SLEEP_SECS: u64 = 10;
const PARTIAL_SAVE_SECS: u64 = 5 * 60;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MapNode {
    pub own_bytes: u64,
    pub files: u64,
    #[serde(default)]
    pub recent_bytes: u64,
    /// 本目录直接子文件里最新的 mtime（unix 秒）；0 表示没有可用时间。
    #[serde(default)]
    pub newest_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub bytes: u64,
    /// 文件 mtime（unix 秒）；0 表示读取失败。
    #[serde(default)]
    pub modified: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DirEntry {
    pub path: String,
    pub bytes: u64,
    pub files: u64,
    #[serde(default)]
    pub recent_bytes: u64,
    /// 子树内所有文件的最新 mtime（unix 秒）；0 表示没有可用时间。
    #[serde(default)]
    pub newest_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DirDelta {
    pub path: String,
    pub before: u64,
    pub after: u64,
    pub delta: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub version: u32,
    pub completed_at: u64,
    pub started_at: u64,
    #[serde(default)]
    pub partial: bool,
    pub total_bytes: u64,
    pub total_files: u64,
    pub volume_total_gb: f64,
    pub volume_used_gb: f64,
    pub volume_free_gb: f64,
    pub dirs: Vec<DirEntry>,
    pub files: Vec<FileEntry>,
    pub deltas: Vec<DirDelta>,
    pub previous_completed_at: u64,
    pub skipped_reparse: u64,
    pub permission_errors: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct MapState {
    pub version: u32,
    pub started_at: u64,
    pub updated_at: u64,
    #[serde(default)]
    pub last_state_saved_at: u64,
    pub queue: VecDeque<String>,
    pub nodes: BTreeMap<String, MapNode>,
    pub large_files: Vec<FileEntry>,
    pub skipped_reparse: u64,
    pub permission_errors: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct DiskMapStatus {
    pub ready: bool,
    pub scanning: bool,
    pub partial: bool,
    pub text: String,
    pub updated_at: u64,
    pub coverage_pct: f64,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn norm_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let trimmed = raw.trim_end_matches('/');
    let mut out = if trimmed.is_empty() {
        "/".to_string()
    } else {
        trimmed.to_string()
    };
    if out.len() >= 2 && out.as_bytes()[1] == b':' {
        let drive = out[..1].to_uppercase();
        out.replace_range(0..1, &drive);
    }
    if out.len() == 2 && out.as_bytes()[1] == b':' {
        out.push('/');
    }
    out
}

fn parent_of(path: &str) -> Option<String> {
    let trimmed = path.trim_end_matches('/');
    if trimmed.len() <= 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        return None;
    }
    let idx = trimmed.rfind('/')?;
    if idx == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
        Some(format!("{}/", &trimmed[..2]))
    } else if idx == 0 {
        None
    } else {
        Some(trimmed[..idx].to_string())
    }
}

fn new_state(root: &str) -> MapState {
    let root = root.to_string();
    let mut nodes = BTreeMap::new();
    nodes.insert(root.clone(), MapNode::default());
    let mut queue = VecDeque::new();
    queue.push_back(root);
    MapState {
        version: MAP_VERSION,
        started_at: now_secs(),
        updated_at: now_secs(),
        last_state_saved_at: 0,
        queue,
        nodes,
        large_files: Vec::new(),
        skipped_reparse: 0,
        permission_errors: 0,
    }
}

fn is_reparse(md: &fs::Metadata) -> bool {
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

fn scan_one(state: &mut MapState) -> bool {
    let Some(dir) = state.queue.pop_front() else {
        return false;
    };
    if !state.nodes.contains_key(&dir) {
        state.nodes.insert(dir.clone(), MapNode::default());
    }
    let read = match fs::read_dir(&dir) {
        Ok(read) => read,
        Err(_) => {
            state.permission_errors += 1;
            return true;
        }
    };
    let mut own_bytes = 0u64;
    let mut files = 0u64;
    let mut recent_bytes = 0u64;
    let mut own_newest = 0u64;
    let now = now_secs();
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(md) = fs::symlink_metadata(&path) else {
            state.permission_errors += 1;
            continue;
        };
        if is_reparse(&md) {
            state.skipped_reparse += 1;
            continue;
        }
        let child = norm_path(&path);
        if md.is_dir() {
            if !state.nodes.contains_key(&child) {
                state.nodes.insert(child.clone(), MapNode::default());
                state.queue.push_back(child);
            }
        } else if md.is_file() {
            let len = md.len();
            own_bytes += len;
            files += 1;
            let modified = md
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            if modified > 0 {
                own_newest = own_newest.max(modified);
            }
            let recently_written = modified > 0 && now.saturating_sub(modified) <= RECENT_SECS;
            if recently_written {
                recent_bytes += len;
            }
            if len >= LARGE_FILE_BYTES {
                state.large_files.push(FileEntry {
                    path: child,
                    bytes: len,
                    modified,
                });
            }
        }
    }
    if let Some(node) = state.nodes.get_mut(&dir) {
        node.own_bytes = node.own_bytes.saturating_add(own_bytes);
        node.files = node.files.saturating_add(files);
        node.recent_bytes = node.recent_bytes.saturating_add(recent_bytes);
        node.newest_secs = node.newest_secs.max(own_newest);
    }
    true
}

#[cfg(test)]
fn scan_all(state: &mut MapState) {
    while scan_one(state) {}
}

fn finalize_state(
    state: &mut MapState,
    previous: Option<&Snapshot>,
    volume: Option<(f64, f64, f64)>,
    now: u64,
    min_dir_bytes: u64,
    min_delta_bytes: i64,
) -> Snapshot {
    let mut agg: BTreeMap<String, (u64, u64, u64, u64)> = BTreeMap::new();
    for (path, node) in &state.nodes {
        if node.own_bytes == 0 && node.files == 0 {
            continue;
        }
        let mut cur = path.clone();
        loop {
            let entry = agg.entry(cur.clone()).or_insert((0, 0, 0, 0));
            entry.0 = entry.0.saturating_add(node.own_bytes);
            entry.1 = entry.1.saturating_add(node.files);
            entry.2 = entry.2.saturating_add(node.recent_bytes);
            entry.3 = entry.3.max(node.newest_secs);
            let Some(parent) = parent_of(&cur) else {
                break;
            };
            if !state.nodes.contains_key(&parent) {
                break;
            }
            cur = parent;
        }
    }

    let mut dirs: Vec<DirEntry> = agg
        .into_iter()
        .filter(|(path, (bytes, _, _, _))| *bytes >= min_dir_bytes && path.as_str() != "C:/")
        .map(|(path, (bytes, files, recent_bytes, newest_secs))| DirEntry {
            path,
            bytes,
            files,
            recent_bytes,
            newest_secs,
        })
        .collect();
    dirs.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    dirs.truncate(MAX_DIRS);

    let mut large_files = state.large_files.clone();
    large_files.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    large_files.truncate(MAX_LARGE_FILES);

    let total_bytes = state
        .nodes
        .values()
        .map(|n| n.own_bytes)
        .fold(0u64, |a, b| a.saturating_add(b));
    let total_files = state
        .nodes
        .values()
        .map(|n| n.files)
        .fold(0u64, |a, b| a.saturating_add(b));

    let (total_gb, used_gb, free_gb) = match volume {
        Some((free, total, used)) => (total, used, free),
        None => (0.0, 0.0, 0.0),
    };

    let deltas = previous
        .filter(|prev| !prev.partial)
        .map(|prev| compute_deltas(prev, &dirs, min_delta_bytes))
        .unwrap_or_default();
    let previous_completed_at = previous
        .filter(|p| !p.partial)
        .map(|p| p.completed_at)
        .unwrap_or(0);

    Snapshot {
        version: MAP_VERSION,
        completed_at: now,
        started_at: state.started_at,
        partial: !state.queue.is_empty(),
        total_bytes,
        total_files,
        volume_total_gb: total_gb,
        volume_used_gb: used_gb,
        volume_free_gb: free_gb,
        dirs,
        files: large_files,
        deltas,
        previous_completed_at,
        skipped_reparse: state.skipped_reparse,
        permission_errors: state.permission_errors,
    }
}

fn compute_deltas(previous: &Snapshot, current: &[DirEntry], min_delta_bytes: i64) -> Vec<DirDelta> {
    let before: BTreeMap<&str, u64> = previous
        .dirs
        .iter()
        .map(|d| (d.path.as_str(), d.bytes))
        .collect();
    let after: BTreeMap<&str, u64> = current.iter().map(|d| (d.path.as_str(), d.bytes)).collect();
    let mut paths: Vec<&str> = before.keys().copied().chain(after.keys().copied()).collect();
    paths.sort();
    paths.dedup();
    let mut deltas = Vec::new();
    for path in paths {
        let old = before.get(path).copied().unwrap_or(0);
        let new = after.get(path).copied().unwrap_or(0);
        let delta = new as i64 - old as i64;
        if delta.abs() >= min_delta_bytes {
            deltas.push(DirDelta {
                path: path.to_string(),
                before: old,
                after: new,
                delta,
            });
        }
    }
    deltas.sort_by(|a, b| b.delta.abs().cmp(&a.delta.abs()).then(a.path.cmp(&b.path)));
    deltas.truncate(MAX_DELTAS);
    deltas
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

fn age_text(seconds: u64) -> String {
    if seconds < 3600 {
        format!("{} 分钟前", (seconds / 60).max(1))
    } else if seconds < 86_400 {
        format!("{} 小时前", seconds / 3600)
    } else {
        format!("{} 天前", seconds / 86_400)
    }
}

pub(crate) fn snapshot_text(snapshot: &Snapshot) -> String {
    let now = now_secs();
    let age = age_text(now.saturating_sub(snapshot.completed_at));
    let coverage = if snapshot.volume_used_gb > 0.0 {
        (snapshot.total_bytes as f64 / (snapshot.volume_used_gb * 1_073_741_824.0) * 100.0)
            .clamp(0.0, 100.0)
    } else {
        0.0
    };
    let when = if snapshot.partial {
        format!("部分地图，仍在后台补全；更新于 {age}")
    } else {
        format!("完成于 {age}")
    };
    let coverage_text = if snapshot.partial && coverage >= 99.5 {
        "已索引空间已达到 C 盘已用量（硬链接/系统文件可能重复计数），仍在后台补全".to_string()
    } else {
        format!("覆盖率 {coverage:.1}%")
    };
    let mut out = String::new();
    out.push_str(&format!(
        "后台目录地图（只读元数据；{when}）：已索引 {} / {} 个文件，C盘已用 {:.1} GB，{coverage_text}。\n",
        format_size(snapshot.total_bytes),
        snapshot.total_files,
        snapshot.volume_used_gb
    ));
    if snapshot.skipped_reparse > 0 || snapshot.permission_errors > 0 {
        out.push_str(&format!(
            "跳过 reparse point {} 个、无权限目录 {} 个（这些位置的大小可能缺失）。\n",
            snapshot.skipped_reparse, snapshot.permission_errors
        ));
    }
    out.push_str("大小按文件逻辑长度统计，硬链接/压缩/稀疏文件与实际磁盘占用会有偏差。\n");
    out.push_str("「最近 7 天写入」按 mtime 统计，不等于净新增；有上次完整快照时以「与上次相比」为准。\n");
    if !snapshot.dirs.is_empty() {
        out.push_str("占用最大的目录（含子目录累计）：\n");
        for dir in snapshot.dirs.iter().take(15) {
            out.push_str(&format!("- {}: {}\n", dir.path, format_size(dir.bytes)));
        }
        let mut recent: Vec<&DirEntry> = snapshot
            .dirs
            .iter()
            .filter(|dir| dir.recent_bytes >= MIN_DIR_BYTES)
            .collect();
        recent.sort_by(|a, b| b.recent_bytes.cmp(&a.recent_bytes));
        if !recent.is_empty() {
            out.push_str("最近 7 天有写入的目录（按写入量，适合判断新增占用）：\n");
            for dir in recent.iter().take(10) {
                out.push_str(&format!(
                    "- {}: 最近写入 {} / 当前总计 {}\n",
                    dir.path,
                    format_size(dir.recent_bytes),
                    format_size(dir.bytes)
                ));
            }
        }
    }
    if !snapshot.deltas.is_empty() {
        out.push_str(&format!(
            "与上次地图相比（{}）：\n",
            age_text(now.saturating_sub(snapshot.previous_completed_at))
        ));
        for delta in snapshot.deltas.iter().take(10) {
            out.push_str(&format!(
                "- {}: {} → {}（{}{}）\n",
                delta.path,
                format_size(delta.before),
                format_size(delta.after),
                if delta.delta >= 0 { "+" } else { "-" },
                format_size(delta.delta.unsigned_abs())
            ));
        }
    }
    if !snapshot.files.is_empty() {
        out.push_str("最大的文件（Top 10，仅供定位；隔离动作仍受白名单目录限制）：\n");
        for file in snapshot.files.iter().take(10) {
            out.push_str(&format!("- {} ({})\n", file.path, format_size(file.bytes)));
        }
    }
    out
}

fn map_path(data_root: &Path) -> PathBuf {
    data_root.join("logs").join(MAP_FILE)
}

fn state_path(data_root: &Path) -> PathBuf {
    data_root.join("logs").join(STATE_FILE)
}

fn read_json<T: for<'de> Deserialize<'de>>(path: &Path) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}

fn write_json<T: Serialize>(path: &Path, value: &T) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let Ok(json) = serde_json::to_vec(value) else {
        return;
    };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, json).is_ok() && fs::rename(&tmp, path).is_err() {
        // Windows 某些文件系统上 rename 不能覆盖目标，退回 copy。
        let _ = fs::copy(&tmp, path);
        let _ = fs::remove_file(&tmp);
    }
}

fn load_snapshot(data_root: &Path) -> Option<Snapshot> {
    let snapshot = read_json::<Snapshot>(&map_path(data_root))?;
    (snapshot.version == MAP_VERSION).then_some(snapshot)
}

fn load_state(data_root: &Path) -> Option<MapState> {
    let state = read_json::<MapState>(&state_path(data_root))?;
    (state.version == MAP_VERSION).then_some(state)
}

fn save_snapshot(data_root: &Path, snapshot: &Snapshot) {
    write_json(&map_path(data_root), snapshot);
    let _ = fs::remove_file(state_path(data_root));
}

/// 部分地图：只更新快照给用户/AI 先用，保留 state 继续断点续扫。
fn save_partial_snapshot(data_root: &Path, snapshot: &Snapshot) {
    write_json(&map_path(data_root), snapshot);
}

fn save_state(data_root: &Path, state: &mut MapState) {
    state.last_state_saved_at = now_secs();
    write_json(&state_path(data_root), state);
}

pub(crate) fn fresh_snapshot(data_root: &Path, max_age: u64) -> Option<Snapshot> {
    let snapshot = load_snapshot(data_root)?;
    let age = now_secs().saturating_sub(snapshot.completed_at);
    (age <= max_age).then_some(snapshot)
}

/// 只有完整地图才算“本轮完成”；部分地图不能阻止后台继续扫描。
fn fresh_complete(data_root: &Path, max_age: u64) -> Option<Snapshot> {
    fresh_snapshot(data_root, max_age).filter(|snapshot| !snapshot.partial)
}

pub(crate) fn status() -> DiskMapStatus {
    let data_root = crate::paths::data_root();
    let snapshot = load_snapshot(&data_root);
    let state = load_state(&data_root);
    let partial = snapshot.as_ref().map(|snap| snap.partial).unwrap_or(false);
    let now = now_secs();
    let (ready, scanning, text, updated_at, coverage_pct) = match snapshot {
        Some(snap) => {
            let age = now.saturating_sub(snap.completed_at);
            let coverage = if snap.volume_used_gb > 0.0 {
                (snap.total_bytes as f64 / (snap.volume_used_gb * 1_073_741_824.0) * 100.0)
                    .clamp(0.0, 100.0)
            } else {
                0.0
            };
            (
                age <= FRESH_SECS,
                state.is_some(),
                snapshot_text(&snap),
                snap.completed_at,
                coverage,
            )
        }
        None => match state {
            Some(st) => (
                false,
                true,
                format!(
                    "奕舒正在利用空闲时间整理 C 盘目录地图：已记录 {} 个目录（{}），待扫描 {} 个；你离开电脑时会继续。",
                    st.nodes.len(),
                    format_size(
                        st.nodes
                            .values()
                            .map(|node| node.own_bytes)
                            .fold(0u64, |a, b| a.saturating_add(b))
                    ),
                    st.queue.len()
                ),
                0,
                0.0,
            ),
            None => (
                false,
                false,
                "奕舒会在你空闲时自动整理 C 盘目录地图，之后回答空间问题就不用现扫了。".to_string(),
                0,
                0.0,
            ),
        },
    };
    DiskMapStatus {
        ready,
        scanning,
        partial,
        text,
        updated_at,
        coverage_pct,
    }
}

#[tauri::command]
pub fn disk_map_status() -> DiskMapStatus {
    status()
}

/// 后台线程：用户空闲时推进扫描；完成一次全盘快照后休息，过期后重新扫。
pub(crate) fn start_background() {
    std::thread::spawn(|| {
        crate::win32::set_current_thread_idle();
        #[allow(unused_mut)]
        let mut start_delay = 60u64;
        #[allow(unused_mut)]
        let mut force = false;
        #[cfg(debug_assertions)]
        if std::env::var("YISHU_DEV_DISK_MAP").as_deref() == Ok("1") {
            start_delay = 5;
            force = true;
        }
        std::thread::sleep(Duration::from_secs(start_delay));
        loop {
            let data_root = crate::paths::data_root();
            if let Some(snapshot) = fresh_complete(&data_root, FULL_RESCAN_SECS) {
                let _ = snapshot;
                std::thread::sleep(Duration::from_secs(600));
                continue;
            }
            if !force && crate::win32::idle_seconds() < IDLE_START_SECS {
                std::thread::sleep(Duration::from_secs(30));
                continue;
            }

            let mut state = load_state(&data_root).unwrap_or_else(|| new_state("C:/"));
            let burst_start = std::time::Instant::now();
            while burst_start.elapsed() < Duration::from_secs(BURST_SECS) {
                if !force && crate::win32::idle_seconds() < IDLE_PAUSE_SECS {
                    break;
                }
                if !scan_one(&mut state) {
                    break;
                }
            }
            state.updated_at = now_secs();
            if state.queue.is_empty() {
                let previous = load_snapshot(&data_root).filter(|snapshot| !snapshot.partial);
                let volume = crate::telemetry::disk_stats("C:/");
                let snapshot = finalize_state(
                    &mut state,
                    previous.as_ref(),
                    volume,
                    now_secs(),
                    MIN_DIR_BYTES,
                    MIN_DELTA_BYTES,
                );
                save_snapshot(&data_root, &snapshot);
                logging::log(&format!(
                    "disk-map: 后台地图完成 {} / {} 个文件，覆盖率 {:.1}%，目录 {} 个",
                    format_size(snapshot.total_bytes),
                    snapshot.total_files,
                    if snapshot.volume_used_gb > 0.0 {
                        snapshot.total_bytes as f64
                            / (snapshot.volume_used_gb * 1_073_741_824.0)
                            * 100.0
                    } else {
                        0.0
                    },
                    snapshot.dirs.len()
                ));
            } else {
                let now = now_secs();
                let due = state.last_state_saved_at == 0
                    || now.saturating_sub(state.last_state_saved_at) >= PARTIAL_SAVE_SECS;
                if due {
                    let volume = crate::telemetry::disk_stats("C:/");
                    let snapshot = finalize_state(
                        &mut state,
                        None,
                        volume,
                        now,
                        MIN_DIR_BYTES,
                        MIN_DELTA_BYTES,
                    );
                    save_partial_snapshot(&data_root, &snapshot);
                    save_state(&data_root, &mut state);
                    logging::log(&format!(
                        "disk-map: 部分地图 {} / 覆盖率 {:.1}%，剩余 {} 个目录",
                        format_size(snapshot.total_bytes),
                        if snapshot.volume_used_gb > 0.0 {
                            (snapshot.total_bytes as f64
                                / (snapshot.volume_used_gb * 1_073_741_824.0)
                                * 100.0)
                                .clamp(0.0, 100.0)
                        } else {
                            0.0
                        },
                        state.queue.len()
                    ));
                }
            }
            std::thread::sleep(Duration::from_secs(BURST_SLEEP_SECS));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yishu-disk-map-{tag}-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn write_file(path: &Path, size: usize) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let mut file = fs::File::create(path).unwrap();
        file.write_all(&vec![0u8; size]).unwrap();
    }

    fn set_mtime(path: &Path, secs: u64) {
        let file = fs::OpenOptions::new().write(true).open(path).unwrap();
        file.set_modified(UNIX_EPOCH + Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn normalizes_and_finds_parent() {
        assert_eq!(norm_path(Path::new("C:\\Users\\Administrator\\")), "C:/Users/Administrator");
        assert_eq!(norm_path(Path::new("C:\\")), "C:/");
        assert_eq!(parent_of("C:/Users/Administrator"), Some("C:/Users".into()));
        assert_eq!(parent_of("C:/Users"), Some("C:/".into()));
        assert_eq!(parent_of("C:/"), None);
    }

    #[test]
    fn aggregates_nested_directories() {
        let root = temp_root("aggregate");
        write_file(&root.join("a/one.bin"), 100);
        write_file(&root.join("a/b/two.bin"), 200);
        write_file(&root.join("c.bin"), 50);

        let mut state = new_state(&norm_path(&root));
        scan_all(&mut state);
        assert!(state.queue.is_empty());
        let snapshot = finalize_state(&mut state, None, None, 1000, 0, 0);
        assert_eq!(snapshot.total_bytes, 350);

        let a = snapshot
            .dirs
            .iter()
            .find(|d| d.path.ends_with("/a"))
            .unwrap();
        assert_eq!(a.bytes, 300);
        assert_eq!(a.recent_bytes, 300);
        let b = snapshot
            .dirs
            .iter()
            .find(|d| d.path.ends_with("/a/b"))
            .unwrap();
        assert_eq!(b.bytes, 200);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn computes_growth_deltas() {
        let root = temp_root("delta");
        write_file(&root.join("a/one.bin"), 100);
        let mut first = new_state(&norm_path(&root));
        scan_all(&mut first);
        let before = finalize_state(&mut first, None, None, 1000, 0, 0);

        write_file(&root.join("a/two.bin"), 300);
        let mut second = new_state(&norm_path(&root));
        scan_all(&mut second);
        let after = finalize_state(&mut second, Some(&before), None, 2000, 0, 0);

        let delta = after
            .deltas
            .iter()
            .find(|d| d.path.ends_with("/a"))
            .unwrap();
        assert_eq!(delta.before, 100);
        assert_eq!(delta.after, 400);
        assert_eq!(delta.delta, 300);
        assert_eq!(after.previous_completed_at, 1000);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn tracks_newest_mtime_through_aggregation() {
        let root = temp_root("newest");
        write_file(&root.join("a/old.bin"), 100);
        write_file(&root.join("a/b/new.bin"), 200);
        let large = root.join("a/large.bin");
        fs::File::create(&large)
            .unwrap()
            .set_len(LARGE_FILE_BYTES)
            .unwrap();

        let old_secs = 1_600_000_000u64;
        let new_secs = 1_700_000_000u64;
        set_mtime(&root.join("a/old.bin"), old_secs);
        set_mtime(&root.join("a/b/new.bin"), new_secs);
        set_mtime(&large, old_secs);

        let mut state = new_state(&norm_path(&root));
        scan_all(&mut state);
        let snapshot = finalize_state(&mut state, None, None, 1_800_000_000, 0, 0);

        let a = snapshot
            .dirs
            .iter()
            .find(|d| d.path.ends_with("/a"))
            .unwrap();
        assert_eq!(a.newest_secs, new_secs);
        let b = snapshot
            .dirs
            .iter()
            .find(|d| d.path.ends_with("/a/b"))
            .unwrap();
        assert_eq!(b.newest_secs, new_secs);
        assert!(snapshot
            .files
            .iter()
            .find(|f| f.path.ends_with("/a/large.bin"))
            .is_some_and(|f| f.modified == old_secs));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn rejects_snapshot_and_state_with_old_version() {
        let root = temp_root("version");
        let snapshot = Snapshot {
            version: MAP_VERSION - 1,
            ..Default::default()
        };
        write_json(&map_path(&root), &snapshot);
        assert!(load_snapshot(&root).is_none());
        let state = MapState {
            version: MAP_VERSION - 1,
            ..Default::default()
        };
        write_json(&state_path(&root), &state);
        assert!(load_state(&root).is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn snapshot_text_reports_coverage_and_growth() {
        let snapshot = Snapshot {
            version: MAP_VERSION,
            completed_at: 1000,
            total_bytes: 2 * 1024 * 1024 * 1024,
            total_files: 42,
            volume_used_gb: 4.0,
            dirs: vec![DirEntry {
                path: "C:/Users/Administrator/AppData/Local".into(),
                bytes: 2 * 1024 * 1024 * 1024,
                files: 42,
                recent_bytes: 1024 * 1024 * 1024,
                newest_secs: 0,
            }],
            deltas: vec![DirDelta {
                path: "C:/Users/Administrator/AppData/Local/Temp".into(),
                before: 1024 * 1024 * 1024,
                after: 3 * 1024 * 1024 * 1024,
                delta: 2 * 1024 * 1024 * 1024,
            }],
            ..Default::default()
        };
        let text = snapshot_text(&snapshot);
        assert!(text.contains("覆盖率 50.0%"));
        assert!(text.contains("最近 7 天有写入的目录"));
        assert!(text.contains("+2.00 GB"));
    }

    #[test]
    fn partial_snapshot_keeps_state_and_has_no_deltas() {
        let root = temp_root("partial");
        write_file(&root.join("a/one.bin"), 100);
        let mut state = new_state(&norm_path(&root));
        assert!(scan_one(&mut state));
        assert!(!state.queue.is_empty());
        let mut snapshot = finalize_state(&mut state, None, None, 3000, 0, 0);
        assert!(snapshot.partial);
        assert!(snapshot.deltas.is_empty());
        save_state(&root, &mut state);
        save_partial_snapshot(&root, &snapshot);
        assert!(state_path(&root).is_file());
        assert!(map_path(&root).is_file());
        assert!(fresh_complete(&root, u64::MAX).is_none());
        snapshot.partial = false;
        save_partial_snapshot(&root, &snapshot);
        assert!(fresh_complete(&root, u64::MAX).is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn state_round_trips_without_touching_real_logs() {
        let root = temp_root("state");
        let mut state = new_state("C:/");
        state.nodes.insert(
            "C:/Users".into(),
            MapNode {
                own_bytes: 123,
                files: 1,
                recent_bytes: 0,
                newest_secs: 0,
            },
        );
        save_state(&root, &mut state);
        state.nodes.get_mut("C:/Users").unwrap().own_bytes = 456;
        save_state(&root, &mut state);
        let loaded = load_state(&root).unwrap();
        assert_eq!(loaded.nodes["C:/Users"].own_bytes, 456);
        let _ = fs::remove_dir_all(&root);
    }
}

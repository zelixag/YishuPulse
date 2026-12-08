//! 陈旧文件识别：基于空闲磁盘地图的 mtime 元数据，找出很久没动过的文件/目录。
//!
//! 设计见 docs/stale-files.md。只读地图快照，不现扫、不读文件内容；
//! 只有 5 个用户数据目录内的**文件**允许隔离，其余（Program Files/AppData 等）只给建议。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::disk_map::{DirEntry, Snapshot};
use crate::steward::{CleanupItem, CleanupPlan};

pub(crate) const DEFAULT_STALE_DAYS: u32 = 180;
pub(crate) const MIN_STALE_DAYS: u32 = 30;
pub(crate) const MAX_STALE_DAYS: u32 = 3650;

const STALE_FILE_MIN_BYTES: u64 = 50 * 1024 * 1024;
const STALE_DIR_MIN_BYTES: u64 = 100 * 1024 * 1024;
const SETTINGS_FILE: &str = "stale-settings.json";
const MAX_EVIDENCE_ITEMS: usize = 10;
const MAX_ACTIONABLE_FILES: usize = 5;
const MAX_ADVICE_ITEMS: usize = 5;
const ACTIONABLE_ROOTS: [&str; 5] = ["Downloads", "Desktop", "Documents", "Videos", "Pictures"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum StaleKind {
    File,
    Dir,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StaleCandidate {
    pub path: String,
    pub bytes: u64,
    pub modified: u64,
    pub kind: StaleKind,
    pub actionable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct StaleSettings {
    #[serde(default = "default_days")]
    days: u32,
}

fn default_days() -> u32 {
    DEFAULT_STALE_DAYS
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn settings_path(data_root: &Path) -> PathBuf {
    data_root.join("logs").join(SETTINGS_FILE)
}

pub(crate) fn clamp_days(days: u32) -> u32 {
    days.clamp(MIN_STALE_DAYS, MAX_STALE_DAYS)
}

/// 读取用户设置的陈旧阈值；缺失/损坏时用默认 180 天。
pub(crate) fn load_days(data_root: &Path) -> u32 {
    fs::read(settings_path(data_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<StaleSettings>(&bytes).ok())
        .map(|settings| clamp_days(settings.days))
        .unwrap_or(DEFAULT_STALE_DAYS)
}

pub(crate) fn save_days(data_root: &Path, days: u32) -> Result<u32, String> {
    let days = clamp_days(days);
    let path = settings_path(data_root);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(&StaleSettings { days }).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(days)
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

fn norm(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_lowercase()
}

fn path_depth(path: &str) -> usize {
    norm(path).matches('/').count()
}

fn days_ago(now: u64, modified: u64) -> u64 {
    now.saturating_sub(modified) / 86_400
}

pub(crate) fn is_under(path: &str, root: &str) -> bool {
    let path = norm(path);
    let root = norm(root);
    path == root || path.starts_with(&format!("{root}/"))
}

fn allowed_roots() -> Vec<String> {
    let Some(home) = std::env::var_os("USERPROFILE").map(PathBuf::from) else {
        return Vec::new();
    };
    ACTIONABLE_ROOTS
        .iter()
        .map(|name| norm(&home.join(name).to_string_lossy()))
        .collect()
}

fn is_actionable(path: &str, roots: &[String]) -> bool {
    roots.iter().any(|root| is_under(path, root))
}

fn excluded(path: &str, data_root: Option<&str>) -> bool {
    let lower = norm(path);
    if lower == "c:/windows" || lower.starts_with("c:/windows/") {
        return true;
    }
    if lower.contains("c:/$recycle.bin") || lower.contains("c:/system volume information") {
        return true;
    }
    if matches!(
        lower.as_str(),
        "c:/pagefile.sys" | "c:/hiberfil.sys" | "c:/swapfile.sys"
    ) {
        return true;
    }
    if let Some(root) = data_root {
        if is_under(&lower, root) {
            return true;
        }
    }
    false
}

/// 纯计算：给定快照和阈值，返回陈旧候选（供快照文本/清理清单使用）。
/// `roots` 用于判定哪些文件可隔离；测试可显式传入，生产用 `allowed_roots()`。
pub(crate) fn stale_candidates_with_roots(
    snapshot: &Snapshot,
    now: u64,
    days: u32,
    data_root: Option<&Path>,
    roots: &[String],
) -> Vec<StaleCandidate> {
    let days = clamp_days(days);
    let cutoff = now.saturating_sub(days as u64 * 86_400);
    let data_root_text = data_root.map(|path| path.to_string_lossy().to_string());
    let mut out = Vec::new();

    for file in &snapshot.files {
        if file.bytes < STALE_FILE_MIN_BYTES || file.modified == 0 || file.modified >= cutoff {
            continue;
        }
        if excluded(&file.path, data_root_text.as_deref()) {
            continue;
        }
        out.push(StaleCandidate {
            path: file.path.clone(),
            bytes: file.bytes,
            modified: file.modified,
            kind: StaleKind::File,
            actionable: is_actionable(&file.path, roots),
        });
    }

    // 先浅后深：保留最浅的陈旧目录，避免父子重复计数。
    let mut dirs: Vec<&DirEntry> = snapshot
        .dirs
        .iter()
        .filter(|dir| {
            dir.bytes >= STALE_DIR_MIN_BYTES
                && dir.newest_secs > 0
                && dir.newest_secs < cutoff
                && !excluded(&dir.path, data_root_text.as_deref())
        })
        .collect();
    dirs.sort_by(|a, b| {
        path_depth(&a.path)
            .cmp(&path_depth(&b.path))
            .then(b.bytes.cmp(&a.bytes))
            .then(a.path.cmp(&b.path))
    });
    let mut chosen: Vec<String> = Vec::new();
    for dir in dirs {
        if chosen.iter().any(|parent| is_under(&dir.path, parent)) {
            continue;
        }
        chosen.push(dir.path.clone());
        out.push(StaleCandidate {
            path: dir.path.clone(),
            bytes: dir.bytes,
            modified: dir.newest_secs,
            kind: StaleKind::Dir,
            // V1 不隔离目录，避免把整个项目/应用误搬走。
            actionable: false,
        });
    }

    out.sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.path.cmp(&b.path)));
    out
}

pub(crate) fn stale_candidates(
    snapshot: &Snapshot,
    now: u64,
    days: u32,
    data_root: Option<&Path>,
) -> Vec<StaleCandidate> {
    stale_candidates_with_roots(snapshot, now, days, data_root, &allowed_roots())
}

/// 给模型的只读证据：陈旧文件/目录 Top N。
pub(crate) fn snapshot_stale_text(
    snapshot: &Snapshot,
    days: u32,
    now: u64,
    data_root: Option<&Path>,
) -> String {
    let days = clamp_days(days);
    let candidates = stale_candidates(snapshot, now, days, data_root);
    let mut out = format!(
        "很久没动过的文件/目录（≥{days} 天未修改，Top {MAX_EVIDENCE_ITEMS}；来源：后台地图）：\n"
    );
    if candidates.is_empty() {
        out.push_str("- 无\n");
        return out;
    }
    for candidate in candidates.iter().take(MAX_EVIDENCE_ITEMS) {
        out.push_str(&format!(
            "- {}{}: {}，最后修改约 {} 天前{}\n",
            candidate.path,
            if candidate.kind == StaleKind::Dir { "/" } else { "" },
            format_size(candidate.bytes),
            days_ago(now, candidate.modified),
            if candidate.actionable {
                "（可隔离）"
            } else {
                "（仅建议）"
            }
        ));
    }
    out
}

pub(crate) fn plan_from_snapshot_with_roots(
    snapshot: &Snapshot,
    days: u32,
    now: u64,
    data_root: Option<&Path>,
    roots: &[String],
) -> CleanupPlan {
    let days = clamp_days(days);
    let candidates = stale_candidates_with_roots(snapshot, now, days, data_root, roots);
    let mut items = Vec::new();

    for (index, candidate) in candidates
        .iter()
        .filter(|c| c.kind == StaleKind::File && c.actionable)
        .take(MAX_ACTIONABLE_FILES)
        .enumerate()
    {
        let name = Path::new(&candidate.path)
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "文件".into());
        items.push(CleanupItem {
            id: format!("stale-file-{index}"),
            priority: "P1".into(),
            title: format!("隔离陈年文件：{name}"),
            size_bytes: candidate.bytes,
            evidence: format!(
                "{}（{}，最后修改约 {} 天前）",
                candidate.path,
                format_size(candidate.bytes),
                days_ago(now, candidate.modified)
            ),
            advice: "确认不是当前项目要用的文件后勾选；移到隔离区，可随时撤销。".into(),
            action: "quarantine_files".into(),
            paths: vec![candidate.path.clone()],
            steps: Vec::new(),
        });
    }

    for (index, candidate) in candidates
        .iter()
        .filter(|c| c.kind == StaleKind::File && !c.actionable)
        .take(MAX_ADVICE_ITEMS)
        .enumerate()
    {
        items.push(CleanupItem {
            id: format!("stale-advice-file-{index}"),
            priority: "P2".into(),
            title: format!("可能是旧应用残留：{}", short_path(&candidate.path)),
            size_bytes: candidate.bytes,
            evidence: format!(
                "{}（{}，最后修改约 {} 天前）",
                candidate.path,
                format_size(candidate.bytes),
                days_ago(now, candidate.modified)
            ),
            advice: "位于应用/系统目录，不建议直接隔离；确认是旧版本残留后手动删除或卸载应用。".into(),
            action: "advice".into(),
            paths: Vec::new(),
            steps: vec![
                "确认没有正在使用的程序依赖它".into(),
                "优先通过应用卸载/设置清理，而不是直接删目录".into(),
            ],
        });
    }

    for (index, candidate) in candidates
        .iter()
        .filter(|c| c.kind == StaleKind::Dir)
        .take(MAX_ADVICE_ITEMS)
        .enumerate()
    {
        items.push(CleanupItem {
            id: format!("stale-dir-{index}"),
            priority: "P2".into(),
            title: format!("很久没动过的目录：{}", short_path(&candidate.path)),
            size_bytes: candidate.bytes,
            evidence: format!(
                "{}（{}，目录内最新文件约 {} 天前）",
                candidate.path,
                format_size(candidate.bytes),
                days_ago(now, candidate.modified)
            ),
            advice: "目录不自动隔离；确认是旧下载/卸载残留后手动删除，或打开目录检查。".into(),
            action: "advice".into(),
            paths: Vec::new(),
            steps: vec![
                "打开目录确认内容是否还有用".into(),
                "确认无用后再手动删除（目录可能是旧应用数据）".into(),
            ],
        });
    }

    let total: u64 = candidates.iter().map(|c| c.bytes).sum();
    let summary = if candidates.is_empty() {
        format!("没有找到 ≥{days} 天未修改的陈旧文件/目录（只统计 ≥50MB 文件、≥100MB 目录）。")
    } else {
        format!(
            "找到 {} 个 ≥{days} 天未修改的候选，共 {}；P1 可隔离文件需你确认，P2 仅建议。",
            candidates.len(),
            format_size(total)
        )
    };
    CleanupPlan { summary, items }
}

pub(crate) fn plan_from_snapshot(
    snapshot: &Snapshot,
    days: u32,
    now: u64,
    data_root: Option<&Path>,
) -> CleanupPlan {
    plan_from_snapshot_with_roots(snapshot, days, now, data_root, &allowed_roots())
}

fn short_path(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    if parts.len() <= 4 {
        return path.to_string();
    }
    format!("…/{}", parts[parts.len() - 3..].join("/"))
}

/// 只读新鲜地图生成陈旧清单；没有新鲜地图时给出可读的 advice，不误导。
pub(crate) fn plan_from_fresh_map(days: u32) -> CleanupPlan {
    let data_root = crate::paths::data_root();
    let days = clamp_days(days);
    let now = now_secs();
    match crate::disk_map::fresh_snapshot(&data_root, 12 * 3600) {
        Some(snapshot) => plan_from_snapshot(&snapshot, days, now, Some(&data_root)),
        None => CleanupPlan {
            summary: "后台磁盘地图还在积累，暂时无法给出陈旧文件清单。".into(),
            items: vec![CleanupItem {
                id: "stale-map-pending".into(),
                priority: "P2".into(),
                title: "后台地图尚未完成".into(),
                size_bytes: 0,
                evidence: "陈旧识别依赖空闲磁盘地图（只读元数据），当前没有 ≤12 小时的新鲜快照。".into(),
                advice: "保持电脑空闲几分钟让奕舒补全地图，或在「C 盘管家」里查看地图进度。".into(),
                action: "advice".into(),
                paths: Vec::new(),
                steps: vec!["保持电脑空闲几分钟，后台地图完成后可再次扫描旧文件".into()],
            }],
        },
    }
}

// ---------- Tauri commands ----------

#[tauri::command]
pub async fn stale_cleanup_plan(days: Option<u32>) -> Result<CleanupPlan, String> {
    let data_root = crate::paths::data_root();
    let days = days.unwrap_or_else(|| load_days(&data_root));
    tauri::async_runtime::spawn_blocking(move || plan_from_fresh_map(days))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn get_stale_settings() -> u32 {
    load_days(&crate::paths::data_root())
}

#[tauri::command]
pub fn set_stale_days(days: u32) -> Result<u32, String> {
    save_days(&crate::paths::data_root(), days)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disk_map::FileEntry;

    fn roots() -> Vec<String> {
        vec![
            "c:/users/test/downloads".to_string(),
            "c:/users/test/desktop".to_string(),
        ]
    }

    fn file(path: &str, bytes: u64, days_old: u64, now: u64) -> FileEntry {
        FileEntry {
            path: path.into(),
            bytes,
            modified: now.saturating_sub(days_old * 86_400),
        }
    }

    fn dir(path: &str, bytes: u64, days_old: u64, now: u64) -> DirEntry {
        DirEntry {
            path: path.into(),
            bytes,
            files: 10,
            recent_bytes: 0,
            newest_secs: now.saturating_sub(days_old * 86_400),
        }
    }

    #[test]
    fn clamps_days_between_30_and_3650() {
        assert_eq!(clamp_days(1), 30);
        assert_eq!(clamp_days(180), 180);
        assert_eq!(clamp_days(99_999), 3650);
    }

    #[test]
    fn threshold_boundary_is_inclusive() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            files: vec![
                file("C:/Users/test/Downloads/a.exe", 60 * 1024 * 1024, 181, now),
                file("C:/Users/test/Downloads/b.exe", 60 * 1024 * 1024, 179, now),
            ],
            ..Default::default()
        };
        let found = stale_candidates_with_roots(&snapshot, now, 180, None, &roots());
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("a.exe"));
        assert!(found[0].actionable);
    }

    #[test]
    fn small_files_and_dirs_are_ignored() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            files: vec![file("C:/Users/test/Downloads/tiny.exe", 10 * 1024 * 1024, 400, now)],
            dirs: vec![dir("C:/Users/test/Downloads/small", 50 * 1024 * 1024, 400, now)],
            ..Default::default()
        };
        assert!(stale_candidates_with_roots(&snapshot, now, 180, None, &roots()).is_empty());
    }

    #[test]
    fn directory_newest_file_decides_staleness() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            dirs: vec![
                dir("C:/Users/test/Downloads/old-app", 200 * 1024 * 1024, 400, now),
                dir("C:/Users/test/Downloads/active-app", 200 * 1024 * 1024, 10, now),
            ],
            ..Default::default()
        };
        let found = stale_candidates_with_roots(&snapshot, now, 180, None, &roots());
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("old-app"));
        assert!(!found[0].actionable);
    }

    #[test]
    fn ancestor_directory_is_kept_once() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            dirs: vec![
                dir("C:/Users/test/Downloads/old-app", 300 * 1024 * 1024, 400, now),
                dir("C:/Users/test/Downloads/old-app/cache", 200 * 1024 * 1024, 400, now),
            ],
            ..Default::default()
        };
        let found = stale_candidates_with_roots(&snapshot, now, 180, None, &roots());
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("old-app"));
    }

    #[test]
    fn excludes_system_paths_and_data_root() {
        let now = 1_800_000_000u64;
        let data_root = Path::new("C:/Users/test/YishuPulse");
        let snapshot = Snapshot {
            files: vec![
                file("C:/Windows/old.dll", 60 * 1024 * 1024, 400, now),
                file("C:/pagefile.sys", 60 * 1024 * 1024, 400, now),
                file("C:/Users/test/YishuPulse/logs/old.bin", 60 * 1024 * 1024, 400, now),
                file("C:/Users/test/Downloads/keep.exe", 60 * 1024 * 1024, 400, now),
            ],
            ..Default::default()
        };
        let found = stale_candidates_with_roots(&snapshot, now, 180, Some(data_root), &roots());
        assert_eq!(found.len(), 1);
        assert!(found[0].path.ends_with("keep.exe"));
    }

    #[test]
    fn actionable_only_inside_user_roots() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            files: vec![
                file("C:/Users/test/Downloads/old.exe", 60 * 1024 * 1024, 400, now),
                file("C:/Users/test/AppData/Local/OldApp/old.dll", 60 * 1024 * 1024, 400, now),
                file("C:/Program Files/OldApp/old.dll", 60 * 1024 * 1024, 400, now),
            ],
            ..Default::default()
        };
        let found = stale_candidates_with_roots(&snapshot, now, 180, None, &roots());
        let actionable: Vec<&StaleCandidate> = found.iter().filter(|c| c.actionable).collect();
        assert_eq!(actionable.len(), 1);
        assert!(actionable[0].path.ends_with("Downloads/old.exe"));
    }

    #[test]
    fn plan_has_quarantine_for_actionable_and_advice_for_rest() {
        let now = 1_800_000_000u64;
        let snapshot = Snapshot {
            files: vec![
                file("C:/Users/test/Downloads/old-installer.exe", 300 * 1024 * 1024, 500, now),
                file("C:/Program Files/OldApp/data.bin", 200 * 1024 * 1024, 500, now),
            ],
            dirs: vec![dir("C:/Users/test/Downloads/old-project", 400 * 1024 * 1024, 500, now)],
            ..Default::default()
        };
        let plan = plan_from_snapshot_with_roots(&snapshot, 180, now, None, &roots());
        assert!(plan.summary.contains("180"));
        let quarantine: Vec<&CleanupItem> = plan
            .items
            .iter()
            .filter(|item| item.action == "quarantine_files")
            .collect();
        assert_eq!(quarantine.len(), 1);
        assert_eq!(quarantine[0].paths.len(), 1);
        assert!(plan
            .items
            .iter()
            .any(|item| item.action == "advice" && item.priority == "P2"));
        assert!(plan.items.iter().any(|item| item.title.contains("目录")));
    }

    #[test]
    fn settings_round_trip_and_clamp() {
        let root = std::env::temp_dir().join(format!(
            "yishu-stale-settings-{}-{}",
            std::process::id(),
            now_secs()
        ));
        let _ = fs::remove_dir_all(&root);
        assert_eq!(load_days(&root), DEFAULT_STALE_DAYS);
        assert_eq!(save_days(&root, 90).unwrap(), 90);
        assert_eq!(load_days(&root), 90);
        assert_eq!(save_days(&root, 5).unwrap(), 30);
        assert_eq!(load_days(&root), 30);
        let _ = fs::remove_dir_all(&root);
    }
}

//! 下载文件夹整理：扫描 → 预览 → 移动 → 写 manifest → 可撤销。
//! 所有移动都限制在 `%USERPROFILE%\Downloads\_整理` 内，manifest 记录原始路径用于恢复。

use std::collections::HashSet;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{conversation, logging, paths};

const ORGANIZE_DIR: &str = "_整理";
const MANIFEST_DIR: &str = ".manifests";

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct OrganizeMove {
    pub from: String,
    pub to: String,
    pub name: String,
    pub category: String,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
pub struct OrganizePlan {
    pub summary: String,
    pub moves: Vec<OrganizeMove>,
    pub total_files: usize,
    pub total_bytes: u64,
}

#[derive(serde::Serialize, Debug)]
pub struct OrganizeResult {
    pub summary: String,
    pub moved: usize,
    pub manifest: String,
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
struct Manifest {
    created: u64,
    moves: Vec<OrganizeMove>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn downloads_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or("USERPROFILE 未设置")?;
    Ok(home.join("Downloads"))
}

fn categorize(ext: &str) -> &'static str {
    match ext.to_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg" | "heic" | "ico" => "图片",
        "mp4" | "mov" | "avi" | "mkv" | "webm" | "flv" | "wmv" => "视频",
        "mp3" | "wav" | "flac" | "aac" | "m4a" | "ogg" => "音频",
        "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt" | "md" | "csv" => {
            "文档"
        }
        "zip" | "rar" | "7z" | "tar" | "gz" | "bz2" | "xz" => "压缩包",
        "exe" | "msi" | "msix" | "appx" => "安装包",
        _ => "其他",
    }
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

fn unique_destination(
    organize_root: &Path,
    category: &str,
    name: &str,
    used: &mut HashSet<String>,
) -> PathBuf {
    let path = Path::new(name);
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| name.to_string());
    let ext = path
        .extension()
        .map(|s| format!(".{}", s.to_string_lossy()))
        .unwrap_or_default();
    let mut candidate = organize_root.join(category).join(name);
    let mut index = 1;
    while candidate.exists() || used.contains(&candidate.to_string_lossy().to_lowercase()) {
        candidate = organize_root
            .join(category)
            .join(format!("{stem} ({index}){ext}"));
        index += 1;
    }
    used.insert(candidate.to_string_lossy().to_lowercase());
    candidate
}

fn plan_from_dir(downloads: &Path) -> Result<OrganizePlan, String> {
    if !downloads.is_dir() {
        return Err(format!("下载文件夹不存在：{}", downloads.display()));
    }
    let organize_root = downloads.join(ORGANIZE_DIR);
    let mut used = HashSet::new();
    let mut moves = Vec::new();
    let mut total_bytes = 0u64;

    let entries = fs::read_dir(downloads).map_err(|e| e.to_string())?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        if name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let ext = path
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let category = categorize(&ext);
        let destination = unique_destination(&organize_root, category, &name, &mut used);
        total_bytes += metadata.len();
        moves.push(OrganizeMove {
            from: path.to_string_lossy().to_string(),
            to: destination.to_string_lossy().to_string(),
            name,
            category: category.to_string(),
        });
    }

    moves.sort_by(|a, b| {
        a.category
            .cmp(&b.category)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });

    let mut counts = std::collections::BTreeMap::<&str, usize>::new();
    for m in &moves {
        *counts.entry(&m.category).or_default() += 1;
    }
    let breakdown = counts
        .iter()
        .map(|(category, count)| format!("{category} {count}"))
        .collect::<Vec<_>>()
        .join(" · ");
    let summary = if moves.is_empty() {
        "下载文件夹已经很整齐，没有需要整理的文件。".to_string()
    } else {
        format!(
            "下载文件夹有 {} 个文件（共 {}），将移动到 Downloads\\{}：{}",
            moves.len(),
            format_size(total_bytes),
            ORGANIZE_DIR,
            breakdown
        )
    };

    Ok(OrganizePlan {
        summary,
        total_files: moves.len(),
        total_bytes,
        moves,
    })
}

fn contains_parent_dir(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn audit(line: &str) {
    let dir = paths::data_root().join("logs");
    let _ = fs::create_dir_all(&dir);
    if let Ok(mut file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("agent-actions.log"))
    {
        let _ = writeln!(file, "{} | {}", now_secs(), line);
    }
}

fn apply_plan_in(plan: &OrganizePlan, downloads: &Path) -> Result<OrganizeResult, String> {
    if plan.moves.is_empty() {
        return Err("没有需要整理的文件".to_string());
    }
    let downloads_canon = fs::canonicalize(downloads).map_err(|e| e.to_string())?;
    let organize_root = downloads.join(ORGANIZE_DIR);
    let manifest_dir = organize_root.join(MANIFEST_DIR);
    fs::create_dir_all(&manifest_dir).map_err(|e| e.to_string())?;

    let mut used = HashSet::new();
    let mut actual_moves = Vec::new();
    for planned in &plan.moves {
        let source = PathBuf::from(&planned.from);
        let source_canon = match fs::canonicalize(&source) {
            Ok(path) => path,
            Err(_) => continue,
        };
        if !source_canon.starts_with(&downloads_canon) || !source_canon.is_file() {
            continue;
        }
        let Some(name) = source_canon.file_name().map(|n| n.to_string_lossy().to_string()) else {
            continue;
        };
        let ext = source_canon
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();
        let actual_category = categorize(&ext).to_string();
        let category = if actual_category == planned.category {
            planned.category.clone()
        } else {
            actual_category
        };
        let destination = unique_destination(&organize_root, &category, &name, &mut used);
        if contains_parent_dir(&destination) {
            continue;
        }
        actual_moves.push(OrganizeMove {
            from: source.to_string_lossy().to_string(),
            to: destination.to_string_lossy().to_string(),
            name,
            category,
        });
    }

    if actual_moves.is_empty() {
        return Err("没有可移动的文件（可能已经被移走）".to_string());
    }

    let manifest_path = manifest_dir.join(format!("organize-{}.json", now_secs()));
    let manifest = Manifest {
        created: now_secs(),
        moves: actual_moves.clone(),
    };
    let json = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    fs::write(&manifest_path, json).map_err(|e| e.to_string())?;

    let mut moved = 0usize;
    for item in &actual_moves {
        let source = PathBuf::from(&item.from);
        let destination = PathBuf::from(&item.to);
        if let Some(parent) = destination.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::rename(&source, &destination).is_ok() {
            moved += 1;
        }
    }

    if moved == 0 {
        let _ = fs::remove_file(&manifest_path);
        return Err("文件移动失败，没有文件被整理".to_string());
    }

    let summary = format!(
        "已整理 {moved} 个文件到 Downloads\\{ORGANIZE_DIR}（共 {}）。如需恢复，说「撤销整理」或右键托盘。",
        format_size(plan.total_bytes)
    );
    Ok(OrganizeResult {
        summary,
        moved,
        manifest: manifest_path.to_string_lossy().to_string(),
    })
}

fn latest_manifest(manifest_dir: &Path) -> Option<PathBuf> {
    let mut manifests: Vec<PathBuf> = fs::read_dir(manifest_dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension()
                .map(|ext| ext.eq_ignore_ascii_case("json"))
                .unwrap_or(false)
        })
        .collect();
    manifests.sort();
    manifests.pop()
}

fn undo_in(downloads: &Path) -> Result<String, String> {
    let organize_root = downloads.join(ORGANIZE_DIR);
    let manifest_dir = organize_root.join(MANIFEST_DIR);
    let Some(manifest_path) = latest_manifest(&manifest_dir) else {
        return Err("没有可撤销的整理记录".to_string());
    };
    let raw = fs::read_to_string(&manifest_path).map_err(|e| e.to_string())?;
    let manifest: Manifest = serde_json::from_str(&raw).map_err(|e| e.to_string())?;

    let mut restored = 0usize;
    for item in manifest.moves.iter().rev() {
        let source = PathBuf::from(&item.to);
        let destination = PathBuf::from(&item.from);
        if !source.is_file() || destination.exists() {
            continue;
        }
        if let Some(parent) = destination.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if fs::rename(&source, &destination).is_ok() {
            restored += 1;
        }
    }

    // 清理空的分类目录（不动 .manifests）
    if let Ok(entries) = fs::read_dir(&organize_root) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() && path.file_name().map(|n| n != MANIFEST_DIR).unwrap_or(false) {
                let _ = fs::remove_dir(&path);
            }
        }
    }

    let undone = manifest_path.with_extension("json.undone");
    let _ = fs::rename(&manifest_path, &undone);
    Ok(format!("已撤销上次整理，恢复 {restored} 个文件到下载文件夹。"))
}

#[tauri::command]
pub fn plan_downloads_organize() -> Result<OrganizePlan, String> {
    let plan = plan_from_dir(&downloads_dir()?)?;
    conversation::log("整理方案", &plan.summary);
    Ok(plan)
}

#[tauri::command]
pub fn apply_downloads_organize(plan: OrganizePlan) -> Result<OrganizeResult, String> {
    let result = apply_plan_in(&plan, &downloads_dir()?)?;
    audit(&format!(
        "organize moved={} manifest={}",
        result.moved, result.manifest
    ));
    logging::log(&format!(
        "organizer: 整理 {} 个文件，manifest={}",
        result.moved, result.manifest
    ));
    conversation::log("整理", &result.summary);
    Ok(result)
}

#[tauri::command]
pub fn undo_last_organize() -> Result<String, String> {
    let message = undo_in(&downloads_dir()?)?;
    audit(&format!("undo-organize {message}"));
    logging::log(&format!("organizer: {message}"));
    conversation::log("撤销整理", &message);
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base() -> PathBuf {
        let base = std::env::temp_dir().join(format!(
            "yishu-organizer-test-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        base
    }

    #[test]
    fn categorizes_extensions() {
        assert_eq!(categorize("JPG"), "图片");
        assert_eq!(categorize("pdf"), "文档");
        assert_eq!(categorize("zip"), "压缩包");
        assert_eq!(categorize("exe"), "安装包");
        assert_eq!(categorize("unknown"), "其他");
    }

    #[test]
    fn plans_applies_and_undoes() {
        let base = temp_base();
        let downloads = base.join("Downloads");
        fs::create_dir_all(&downloads).unwrap();
        fs::write(downloads.join("a.jpg"), b"img").unwrap();
        fs::write(downloads.join("b.pdf"), b"doc").unwrap();
        fs::write(downloads.join("c.zip"), b"zip").unwrap();
        fs::create_dir_all(downloads.join("keep")).unwrap();

        let plan = plan_from_dir(&downloads).unwrap();
        assert_eq!(plan.total_files, 3);
        assert!(plan.moves.iter().any(|m| m.category == "图片"));
        assert!(plan.moves.iter().any(|m| m.category == "文档"));
        assert!(plan.moves.iter().any(|m| m.category == "压缩包"));

        let result = apply_plan_in(&plan, &downloads).unwrap();
        assert_eq!(result.moved, 3);
        assert!(downloads.join(ORGANIZE_DIR).join("图片").join("a.jpg").is_file());
        assert!(!downloads.join("a.jpg").exists());
        assert!(Path::new(&result.manifest).is_file());

        let message = undo_in(&downloads).unwrap();
        assert!(message.contains("3"));
        assert!(downloads.join("a.jpg").is_file());
        assert!(downloads.join("b.pdf").is_file());
        assert!(!downloads.join(ORGANIZE_DIR).join("图片").exists());

        let _ = fs::remove_dir_all(&base);
    }
}

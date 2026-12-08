//! C 盘搬家到 D 盘：候选分析 + 用户确认后的安全搬运/撤销。
//!
//! 安全边界见 docs/c-drive-migration.md：
//! - 只允许当前用户目录下的用户数据/开发缓存白名单；
//! - 复制校验通过后才删源；失败保留源；
//! - 目录搬完在源路径建 junction，原路径仍可用；
//! - 全程 manifest + 可撤销。

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::disk_map::Snapshot;
use crate::{logging, paths, telemetry};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const DEST_ROOT: &str = "D:/YishuPulse/Moved";
const MIN_DIR_BYTES: u64 = 1024 * 1024 * 1024;
const MIN_FILE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const FREE_MARGIN_BYTES: u64 = 1024 * 1024 * 1024;

static MIGRATION_RUNNING: AtomicBool = AtomicBool::new(false);

struct MigrationGuard;

impl Drop for MigrationGuard {
    fn drop(&mut self) {
        MIGRATION_RUNNING.store(false, Ordering::SeqCst);
    }
}

#[repr(C)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const FOLDER_DOWNLOADS: Guid = Guid {
    data1: 0x374D_E290,
    data2: 0x123F,
    data3: 0x4565,
    data4: [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B],
};
const FOLDER_DESKTOP: Guid = Guid {
    data1: 0xB4BF_CC3A,
    data2: 0xDB2C,
    data3: 0x424C,
    data4: [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41],
};
const FOLDER_DOCUMENTS: Guid = Guid {
    data1: 0xFDD3_9AD0,
    data2: 0x238F,
    data3: 0x46AF,
    data4: [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7],
};
const FOLDER_PICTURES: Guid = Guid {
    data1: 0x33E2_8130,
    data2: 0x4E1E,
    data3: 0x4676,
    data4: [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB],
};
const FOLDER_VIDEOS: Guid = Guid {
    data1: 0x1898_9B1D,
    data2: 0x99B5,
    data3: 0x455B,
    data4: [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC],
};

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHSetKnownFolderPath(
        rfid: *const Guid,
        dw_flags: u32,
        h_token: *mut c_void,
        path: *const u16,
    ) -> i32;
}

fn set_known_folder(path: &str, guid: &Guid) -> bool {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    let hr = unsafe { SHSetKnownFolderPath(guid, 0, std::ptr::null_mut(), wide.as_ptr()) };
    hr == 0
}

fn known_folder_for(source: &str, home: &str) -> Option<&'static Guid> {
    let rel = source
        .strip_prefix(home)?
        .trim_start_matches('/')
        .to_lowercase();
    match rel.as_str() {
        "downloads" => Some(&FOLDER_DOWNLOADS),
        "desktop" => Some(&FOLDER_DESKTOP),
        "documents" => Some(&FOLDER_DOCUMENTS),
        "pictures" => Some(&FOLDER_PICTURES),
        "videos" => Some(&FOLDER_VIDEOS),
        _ => None,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationCandidate {
    pub id: String,
    pub source: String,
    pub label: String,
    pub size_bytes: u64,
    pub kind: String,
    pub destination: String,
    pub risk: String,
    pub reason: String,
    pub junction: bool,
    /// 目标已存在等情况下给出原因：候选仍展示，但不能勾选执行。
    #[serde(default)]
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationSuggestion {
    pub id: String,
    pub label: String,
    pub source: String,
    pub size_bytes: u64,
    /// system = 系统项；manual = 可手动搬；keep = 不建议搬
    pub kind: String,
    pub risk: String,
    pub reason: String,
    #[serde(default)]
    pub steps: Vec<String>,
    /// 固定操作 ID（白名单）；为空表示只建议、不自动执行。
    #[serde(default)]
    pub operation: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeleteState {
    #[default]
    None,
    Pending,
    Done,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MigrationEntry {
    pub source: String,
    pub destination: String,
    pub kind: String,
    pub size_bytes: u64,
    pub files: u64,
    pub moved_at: u64,
    pub junction: bool,
    pub status: String,
    /// 删源前先改名的目录/文件：C 盘残留，删不掉时留待后台重试。
    #[serde(default)]
    pub staged_source: Option<String>,
    #[serde(default)]
    pub delete_state: DeleteState,
    /// 最近一次失败原因（可读），用于 UI 提示。
    #[serde(default)]
    pub last_error: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Manifest {
    entries: Vec<MigrationEntry>,
}

#[derive(Debug, Serialize)]
pub struct MigrationScan {
    pub dest_root: String,
    pub dest_free_gb: f64,
    pub candidates: Vec<MigrationCandidate>,
    pub suggestions: Vec<MigrationSuggestion>,
    pub entries: Vec<MigrationEntry>,
}

#[derive(Debug, Serialize)]
pub struct MigrationFailure {
    pub source: String,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct MigrationMoveResult {
    pub dest_root: String,
    pub freed_bytes: u64,
    pub moved: Vec<MigrationEntry>,
    pub failed: Vec<MigrationFailure>,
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

pub(crate) fn norm_path(path: &Path) -> String {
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

fn home_dir() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// 解析真实路径并去掉 Windows `\\?\` 前缀；搬家的源路径必须先经过它，
/// 防止 `..` 或链接绕过白名单。
fn canonical_source(source: &str) -> Result<String, String> {
    let canonical = fs::canonicalize(source).map_err(|e| format!("源路径不可访问：{e}"))?;
    let text = canonical.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    Ok(norm_path(Path::new(text)))
}

fn dest_for(source: &str, dest_root: &Path) -> String {
    let normalized = source.replace('\\', "/");
    let stripped = normalized
        .strip_prefix("C:/")
        .or_else(|| normalized.strip_prefix("c:/"))
        .unwrap_or(&normalized);
    let stripped = stripped.trim_start_matches('/');
    norm_path(&dest_root.join("C").join(stripped))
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

fn dir_specs(home: &Path) -> Vec<(String, String, String, String, bool)> {
    let mut specs = Vec::new();
    for (name, label, risk, reason, junction) in [
        (
            "workspace",
            "workspace 项目目录",
            "medium-high",
            "项目目录，搬前请保存并关闭 IDE；源路径会保留 junction",
            true,
        ),
        (
            "Downloads",
            "下载文件夹",
            "medium",
            "个人文件，确认没有正在下载的任务；源路径会保留 junction",
            true,
        ),
        (
            "Desktop",
            "桌面",
            "medium",
            "个人文件，确认没有程序依赖桌面路径；源路径会保留 junction",
            true,
        ),
        (
            "Documents",
            "文档",
            "medium",
            "个人文件，源路径会保留 junction",
            true,
        ),
        (
            "Videos",
            "视频",
            "medium",
            "大文件，源路径会保留 junction",
            true,
        ),
        (
            "Pictures",
            "图片",
            "medium",
            "个人文件，源路径会保留 junction",
            true,
        ),
        (
            "YishuPulse/desktop/src-tauri/target",
            "YishuPulse 的 Rust 构建缓存",
            "low",
            "可重新生成；搬前停掉 tauri dev / cargo",
            true,
        ),
        (
            ".gradle",
            "Gradle 缓存",
            "low",
            "可重新下载/生成；搬前关闭 Android Studio / Gradle",
            true,
        ),
        (
            ".cargo",
            "Cargo 缓存与工具链",
            "medium",
            "包含工具链和 crate 缓存；搬前关闭 cargo；源路径会保留 junction",
            true,
        ),
        (
            ".m2",
            "Maven 缓存",
            "low",
            "可重新下载；搬前关闭 Maven / IDE",
            true,
        ),
        (
            "AppData/Local/pnpm/store",
            "pnpm 全局 store",
            "low",
            "可重新下载；搬前停掉 pnpm dev",
            true,
        ),
        (
            "AppData/Local/npm-cache",
            "npm 缓存",
            "low",
            "可重新下载；搬前停掉 npm",
            true,
        ),
        (
            "AppData/Local/pip/cache",
            "pip 缓存",
            "low",
            "可重新下载；搬前停掉 pip",
            true,
        ),
        (
            ".llmwiki",
            "LLM Wiki 数据",
            "medium",
            "知识库原始材料；搬后原路径保留 junction",
            true,
        ),
        (
            ".lmstudio",
            "LM Studio 模型",
            "medium",
            "本地模型文件；搬后原路径保留 junction；如应用内写死路径需再确认",
            true,
        ),
        (
            ".openclaw",
            "OpenClaw 数据/缓存",
            "medium",
            "agent 数据与缓存；搬前先关闭 OpenClaw",
            true,
        ),
        (
            "githubpro",
            "GitHub 项目目录",
            "medium",
            "项目代码；搬前关闭 IDE / dev server；搬后原路径保留 junction",
            true,
        ),
        (
            ".cursor/extensions",
            "Cursor 扩展",
            "medium",
            "IDE 扩展；搬后原路径保留 junction；如 IDE 识别异常可撤销",
            true,
        ),
        (
            ".vscode/extensions",
            "VS Code 扩展",
            "medium",
            "IDE 扩展；搬后原路径保留 junction；如 IDE 识别异常可撤销",
            true,
        ),
    ] {
        let path = home.join(name);
        specs.push((
            norm_path(&path),
            label.to_string(),
            risk.to_string(),
            reason.to_string(),
            junction,
        ));
    }
    specs
}

pub(crate) fn allowed_source(source: &str) -> bool {
    let home = norm_path(&home_dir());
    let normalized = norm_path(Path::new(source));
    allowed_under(&normalized, &home)
}

fn allowed_under(normalized: &str, home: &str) -> bool {
    let lower = normalized.to_lowercase();
    let home_lower = home.to_lowercase();
    if !lower.starts_with(&home_lower) {
        return false;
    }
    for blocked in [
        "/windows",
        "/program files",
        "/programdata",
        "/appdata/roaming",
        "/appdata/local/packages",
        "\\windows",
        "\\program files",
        "\\programdata",
    ] {
        if lower.contains(blocked) {
            return false;
        }
    }
    let rel = lower
        .strip_prefix(&home_lower)
        .unwrap_or("")
        .trim_start_matches('/');
    let exact_or_child = |name: &str| {
        rel == name.to_lowercase() || rel.starts_with(&format!("{}/", name.to_lowercase()))
    };
    // 用户数据目录允许目录本身和内部大文件。
    for name in ["downloads", "desktop", "documents", "videos", "pictures"] {
        if exact_or_child(name) {
            return true;
        }
    }
    // workspace 只允许目录本身，避免误搬项目里的单文件。
    if rel == "workspace" {
        return true;
    }
    let allowed_exact = [
        "yishupulse/desktop/src-tauri/target",
        ".gradle",
        ".cargo",
        ".m2",
        "appdata/local/pnpm/store",
        "appdata/local/npm-cache",
        "appdata/local/pip/cache",
    ];
    allowed_exact.contains(&rel)
}

pub(crate) fn candidates_from_snapshot(
    snapshot: &Snapshot,
    home: &Path,
    dest_root: &Path,
) -> Vec<MigrationCandidate> {
    let mut dir_sizes: HashMap<&str, u64> = HashMap::new();
    for dir in &snapshot.dirs {
        dir_sizes.insert(dir.path.as_str(), dir.bytes);
    }
    let home_norm = norm_path(home);
    let manifest = load_manifest(dest_root);
    let recorded: HashSet<&str> = manifest
        .entries
        .iter()
        .filter(|entry| entry.status == "moved" || entry.status == "copied")
        .map(|entry| entry.source.as_str())
        .collect();
    let mut candidates = Vec::new();
    let mut selected_dirs: Vec<String> = Vec::new();

    for (source, label, risk, reason, junction) in dir_specs(home) {
        if !allowed_under(&source, &home_norm) {
            continue;
        }
        if recorded.contains(source.as_str()) {
            // 已有搬过 / copied 记录，统一在「已搬」区域处理，不重复出现在候选里。
            continue;
        }
        let Some(size) = dir_sizes.get(source.as_str()).copied() else {
            continue;
        };
        if size < MIN_DIR_BYTES {
            continue;
        }
        let destination = dest_for(&source, dest_root);
        let blocked = Path::new(&destination).exists().then(|| {
            "D 盘已有同名目录（可能是上次搬迁中断留下的副本）；先核对并处理它，再重新扫描"
                .to_string()
        });
        candidates.push(MigrationCandidate {
            id: source.clone(),
            source: source.clone(),
            label: label.clone(),
            size_bytes: size,
            kind: "dir".into(),
            destination,
            risk: risk.clone(),
            reason: reason.clone(),
            junction,
            blocked,
        });
        selected_dirs.push(source);
    }

    for file in &snapshot.files {
        if file.bytes < MIN_FILE_BYTES {
            continue;
        }
        let source = norm_path(Path::new(&file.path));
        if recorded.contains(source.as_str()) {
            continue;
        }
        if !allowed_under(&source, &home_norm) {
            continue;
        }
        if selected_dirs.iter().any(|dir| {
            source
                .to_lowercase()
                .starts_with(&format!("{}/", dir.to_lowercase()))
        }) {
            continue;
        }
        let destination = dest_for(&source, dest_root);
        let blocked = Path::new(&destination).exists().then(|| {
            "D 盘已有同名文件（可能是上次搬迁中断留下的副本）；先核对并处理它，再重新扫描"
                .to_string()
        });
        candidates.push(MigrationCandidate {
            id: source.clone(),
            source: source.clone(),
            label: Path::new(&source)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| source.clone()),
            size_bytes: file.bytes,
            kind: "file".into(),
            destination,
            risk: "medium".into(),
            reason: "大文件；搬走后原路径不再存在，请确认没有程序依赖".into(),
            junction: false,
            blocked,
        });
    }

    candidates.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    candidates
}

/// 「全部建议」：自动搬之外，把系统项 / 可手动搬 / 不建议整体搬也列出来，
/// 让用户能看到把 C 盘压小需要处理什么（这里的项不会自动执行）。
pub(crate) fn suggestions_from_snapshot(
    snapshot: &Snapshot,
    home: &Path,
) -> Vec<MigrationSuggestion> {
    const MIN_SUGGEST_BYTES: u64 = 100 * 1024 * 1024;
    let home_norm = norm_path(home);
    let mut out = Vec::new();

    let mut push = |id: &str,
                    label: &str,
                    source: &str,
                    size: u64,
                    kind: &str,
                    risk: &str,
                    reason: &str,
                    steps: &[&str]| {
        if size < MIN_SUGGEST_BYTES {
            return;
        }
        out.push(MigrationSuggestion {
            id: id.to_string(),
            label: label.to_string(),
            source: source.to_string(),
            size_bytes: size,
            kind: kind.to_string(),
            risk: risk.to_string(),
            reason: reason.to_string(),
            steps: steps.iter().map(|step| step.to_string()).collect(),
            operation: String::new(),
        });
    };

    if let Some(size) = snapshot_file_size(snapshot, "C:/pagefile.sys") {
        push(
            "pagefile",
            "页面文件 pagefile.sys",
            "C:/pagefile.sys",
            size,
            "system",
            "medium",
            "系统页面文件，不能直接删除；需要根据内存/提交量决定大小或位置，并重启生效；当前只给步骤，不自动执行。",
            &[
                "系统属性 → 高级 → 性能设置 → 高级 → 虚拟内存",
                "取消自动管理，把分页文件移到 D 盘或调小",
                "需要重启生效；不要直接删除 pagefile.sys",
            ],
        );
    }

    if let Some(size) = snapshot_file_size(snapshot, "C:/hiberfil.sys") {
        push(
            "hiberfil",
            "休眠文件 hiberfil.sys",
            "C:/hiberfil.sys",
            size,
            "system",
            "medium",
            "系统的休眠镜像；不用休眠时可以关闭休眠释放空间。",
            &[
                "如果不用休眠：管理员 PowerShell 执行 powercfg /h off",
                "需要保留休眠时不要直接删除，可在电源设置里调整",
            ],
        );
    }

    if let Some(size) = snapshot_dir_size(snapshot, "C:/Windows/WinSxS") {
        push(
            "winsxs",
            "Windows 组件存储 WinSxS",
            "C:/Windows/WinSxS",
            size,
            "system",
            "medium",
            "系统组件缓存，不能手动删；可用 DISM 清理旧组件。",
            &[
                "管理员 PowerShell 执行 DISM /Online /Cleanup-Image /StartComponentCleanup",
                "也可以先做磁盘清理 → 清理系统文件；不要手动删除 WinSxS",
            ],
        );
    }

    if let Some(size) = snapshot_dir_size(snapshot, "C:/$Recycle.Bin") {
        push(
            "recycle-bin",
            "回收站",
            "C:/$Recycle.Bin",
            size,
            "system",
            "low",
            "回收站里的文件仍占 C 盘空间，确认不需要后可以清空。",
            &["右键回收站 → 清空回收站"],
        );
    }

    let restore_bytes: u64 = snapshot
        .files
        .iter()
        .filter(|file| {
            file.path
                .to_lowercase()
                .starts_with("c:/system volume information/")
        })
        .map(|file| file.bytes)
        .sum();
    push(
        "restore-points",
        "系统还原点 / 卷影副本",
        "C:/System Volume Information",
        restore_bytes,
        "system",
        "medium",
        "系统还原和卷影复制占用；保留最近一个还原点即可。",
        &[
            "磁盘清理 → 清理系统文件 → 系统还原和卷影复制",
            "vssadmin list shadowstorage 查看占用",
            "按需执行 vssadmin resize shadowstorage /for=C: /on=C: /maxsize=5%",
        ],
    );

    let wsl = files_under(
        snapshot,
        &format!("{home_norm}/AppData/Local/wsl/"),
        ".vhdx",
    );
    push(
        "wsl",
        "WSL 虚拟磁盘",
        "AppData/Local/wsl",
        wsl,
        "manual",
        "medium",
        "WSL 发行版的 ext4 虚拟磁盘；可用 WSL 自带命令迁到 D 盘。",
        &[
            "管理员 PowerShell 执行 wsl --shutdown",
            "新版 WSL：wsl --manage <发行版> --move D:\\WSL\\<发行版>",
            "旧版 WSL：wsl --export / --unregister / --import 三步迁移",
        ],
    );

    let docker = files_under(
        snapshot,
        &format!("{home_norm}/AppData/Local/Docker/wsl/"),
        ".vhdx",
    );
    push(
        "docker",
        "Docker 虚拟磁盘",
        "AppData/Local/Docker/wsl",
        docker,
        "manual",
        "medium",
        "Docker Desktop 的数据盘；在 Docker 设置里可以改位置。",
        &[
            "Docker Desktop → Settings → Resources → Advanced → Disk image location 改到 D 盘",
            "改前可先 docker system prune 清理未使用的镜像/容器",
            "应用后 Docker 会复制并迁移虚拟磁盘",
        ],
    );

    let claude_vm = files_under(
        snapshot,
        &format!("{home_norm}/AppData/Local/Packages/claude_"),
        ".vhdx",
    );
    push(
        "claude-vm",
        "Claude 桌面端虚拟机镜像",
        "AppData/Local/Packages/Claude_*",
        claude_vm,
        "manual",
        "medium-high",
        "应用自己的虚拟机镜像，不建议手动搬；在应用内清理本地数据更安全。",
        &[
            "在 Claude 桌面端设置里清理本地缓存 / 模型",
            "退出应用后可按需删除缓存目录，应用会重新下载",
            "不要删除正在运行或正在使用的镜像",
        ],
    );

    if let Some(size) = snapshot_dir_size(snapshot, &format!("{home_norm}/AppData/Local/Android/Sdk")) {
        push(
            "android-sdk",
            "Android SDK / 系统镜像",
            &format!("{home_norm}/AppData/Local/Android/Sdk"),
            size,
            "manual",
            "low",
            "Android SDK 和模拟器镜像；可用 SDK Manager 删掉不用的版本。",
            &[
                "Android Studio → SDK Manager 删除不需要的 system image",
                "或把 SDK 路径改到 D 盘（同步 ANDROID_HOME）",
            ],
        );
    }

    if let Some(dir) = snapshot
        .dirs
        .iter()
        .find(|dir| dir.path.to_lowercase().ends_with("/.claude/worktrees"))
    {
        push(
            "worktrees",
            "Git worktrees（Claude 工作树）",
            &dir.path,
            dir.bytes,
            "manual",
            "medium",
            "开发用的工作树，不是普通数据；建议清理不用的，而不是搬家。",
            &[
                "在对应仓库执行 git worktree list",
                "对不用的执行 git worktree remove <路径>",
                "再执行 git worktree prune",
            ],
        );
    }

    let appdata_local = format!("{home_norm}/AppData/Local");
    if let Some(size) = snapshot_dir_size(snapshot, &appdata_local) {
        push(
            "appdata-local",
            "AppData/Local（不建议整体搬）",
            &appdata_local,
            size,
            "keep",
            "medium-high",
            "应用私有数据，整体搬或建 junction 可能破坏应用；请按上面的 WSL / Docker / Claude / Android 等具体项处理。",
            &[],
        );
    }
    let appdata_roaming = format!("{home_norm}/AppData/Roaming");
    if let Some(size) = snapshot_dir_size(snapshot, &appdata_roaming) {
        push(
            "appdata-roaming",
            "AppData/Roaming（不建议整体搬）",
            &appdata_roaming,
            size,
            "keep",
            "medium-high",
            "应用配置和私有数据，整体搬可能丢配置或破坏应用；请按应用设置逐个迁移。",
            &[],
        );
    }

    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    out.truncate(14);
    for item in &mut out {
        item.operation = match item.id.as_str() {
            "hiberfil" => "disable_hibernation".into(),
            "winsxs" => "cleanup_winsxs".into(),
            "recycle-bin" => "clear_recycle_bin".into(),
            "restore-points" => "shrink_shadow_storage".into(),
            _ => String::new(),
        };
    }
    out
}

fn snapshot_dir_size(snapshot: &Snapshot, path: &str) -> Option<u64> {
    snapshot
        .dirs
        .iter()
        .find(|dir| dir.path.eq_ignore_ascii_case(path))
        .map(|dir| dir.bytes)
        .filter(|bytes| *bytes > 0)
}

fn snapshot_file_size(snapshot: &Snapshot, path: &str) -> Option<u64> {
    snapshot
        .files
        .iter()
        .find(|file| file.path.eq_ignore_ascii_case(path))
        .map(|file| file.bytes)
        .filter(|bytes| *bytes > 0)
}

fn files_under(snapshot: &Snapshot, prefix: &str, suffix: &str) -> u64 {
    let prefix = prefix.to_lowercase();
    let suffix = suffix.to_lowercase();
    snapshot
        .files
        .iter()
        .filter(|file| {
            let lower = file.path.to_lowercase();
            lower.starts_with(&prefix) && lower.ends_with(&suffix)
        })
        .map(|file| file.bytes)
        .sum()
}

fn manifest_path(dest_root: &Path) -> PathBuf {
    dest_root.join("manifest.json")
}
fn load_manifest(dest_root: &Path) -> Manifest {
    fs::read(manifest_path(dest_root))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_manifest(dest_root: &Path, manifest: &Manifest) -> Result<(), String> {
    fs::create_dir_all(dest_root).map_err(|e| e.to_string())?;
    let path = manifest_path(dest_root);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(manifest).map_err(|e| e.to_string())?;
    fs::write(&tmp, json).map_err(|e| e.to_string())?;
    if fs::rename(&tmp, &path).is_err() {
        fs::copy(&tmp, &path).map_err(|e| e.to_string())?;
        let _ = fs::remove_file(&tmp);
    }
    Ok(())
}

fn walk_stats(path: &Path) -> Result<(u64, u64), String> {
    let md = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if is_reparse(path) {
        return Ok((0, 0));
    }
    if md.is_file() {
        return Ok((md.len(), 1));
    }
    if !md.is_dir() {
        return Ok((0, 0));
    }
    let mut bytes = 0u64;
    let mut files = 0u64;
    for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let child = entry.path();
        let Ok(md) = fs::symlink_metadata(&child) else {
            continue;
        };
        if is_reparse(&child) {
            continue;
        }
        if md.is_dir() {
            let (b, f) = walk_stats(&child)?;
            bytes = bytes.saturating_add(b);
            files = files.saturating_add(f);
        } else if md.is_file() {
            bytes = bytes.saturating_add(md.len());
            files = files.saturating_add(1);
        }
    }
    Ok((bytes, files))
}

fn robocopy(source: &Path, destination: &Path) -> Result<(), String> {
    let src = source.to_string_lossy().replace('/', "\\");
    let dst = destination.to_string_lossy().replace('/', "\\");
    let mut command = Command::new("robocopy");
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let output = command
        .args([
            src.as_str(),
            dst.as_str(),
            "/E",
            "/COPY:DAT",
            "/DCOPY:DAT",
            "/R:1",
            "/W:1",
            "/XJ",
            "/NFL",
            "/NDL",
            "/NJH",
            "/NJS",
            "/NP",
        ])
        .output()
        .map_err(|e| format!("robocopy 启动失败：{e}"))?;
    let code = output.status.code().unwrap_or(16);
    if code < 8 {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        Err(format!(
            "robocopy 失败（exit {code}）：{}",
            stderr.chars().take(300).collect::<String>()
        ))
    }
}

fn create_junction(source: &Path, destination: &Path) -> bool {
    let src = source.to_string_lossy().replace('/', "\\");
    let dst = destination.to_string_lossy().replace('/', "\\");
    let mut command = Command::new("cmd");
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
        .args(["/C", "mklink", "/J", src.as_str(), dst.as_str()])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

fn remove_junction(source: &Path) -> Result<(), String> {
    let src = source.to_string_lossy().replace('/', "\\");
    let mut command = Command::new("cmd");
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    let status = command
        .args(["/C", "rmdir", src.as_str()])
        .status()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err("删除 junction 失败".into())
    }
}

/// 删源前的改名目标：必须与源同父目录（同卷，rename 原子）。
fn staged_path(source: &Path) -> PathBuf {
    let name = source
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "source".into());
    let parent = source
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    parent.join(format!(
        "{name}.yishu-deleting-{}-{}",
        now_secs(),
        std::process::id()
    ))
}

fn staged_is_allowed(source: &str, staged: &str) -> bool {
    let source_norm = norm_path(Path::new(source));
    let staged_norm = norm_path(Path::new(staged));
    if staged_norm == source_norm {
        return false;
    }
    let Some(source_parent) = parent_of_path(&source_norm) else {
        return false;
    };
    let Some(staged_parent) = parent_of_path(&staged_norm) else {
        return false;
    };
    if !source_parent.eq_ignore_ascii_case(&staged_parent) {
        return false;
    }
    let Some(name) = source_norm.rsplit('/').next() else {
        return false;
    };
    let Some(staged_name) = staged_norm.rsplit('/').next() else {
        return false;
    };
    staged_name
        .to_lowercase()
        .starts_with(&format!("{}.yishu-deleting-", name.to_lowercase()))
}

fn parent_of_path(path: &str) -> Option<String> {
    let cut = path.rfind('/')?;
    if cut == 0 {
        return None;
    }
    Some(path[..cut].to_string())
}

/// 删除普通文件或目录；返回是否删干净。不跟随 reparse point。
fn delete_path(path: &Path) -> bool {
    let Ok(md) = fs::symlink_metadata(path) else {
        return true; // 已不存在视为成功
    };
    if md.is_dir() && !is_reparse(path) {
        fs::remove_dir_all(path).is_ok()
    } else {
        fs::remove_file(path).is_ok()
    }
}

/// 后台重试：清理 manifest 里 delete_state=pending 的 staged 残留。
/// 只删「源父目录下的 <name>.yishu-deleting-*」，不碰 D 副本。
pub(crate) fn retry_pending_cleanups_in(dest_root: &Path) {
    let mut manifest = load_manifest(dest_root);
    let mut changed = false;
    for item in manifest.entries.iter_mut() {
        if item.delete_state != DeleteState::Pending {
            continue;
        }
        let Some(staged) = item.staged_source.clone() else {
            item.delete_state = DeleteState::None;
            changed = true;
            continue;
        };
        if !staged_is_allowed(&item.source, &staged) {
            logging::log(&format!(
                "migrate: 拒绝清理不在源父目录的残留 {}",
                staged
            ));
            item.delete_state = DeleteState::None;
            changed = true;
            continue;
        }
        if delete_path(Path::new(&staged)) {
            logging::log(&format!("migrate: 已清理 C 盘残留 {}", staged));
            item.staged_source = None;
            item.delete_state = DeleteState::Done;
            changed = true;
        }
    }
    if changed {
        let _ = save_manifest(dest_root, &manifest);
    }
}

pub(crate) fn retry_pending_cleanups() {
    retry_pending_cleanups_in(&PathBuf::from(DEST_ROOT));
}

/// 搬运单个目录/文件。`junction` 仅对目录生效。
/// `resume=true` 时允许目标已存在：继续复制缺失/更新的文件，不删除目标已有内容；
/// 校验通过后才删源。`on_phase` 用于把真实阶段报给进度面板。
fn move_one(
    source: &str,
    dest_root: &Path,
    make_junction: bool,
    resume: bool,
    on_phase: &dyn Fn(&str),
) -> Result<MigrationEntry, String> {
    let source_norm = canonical_source(source)?;
    let source_path = PathBuf::from(&source_norm);
    if !source_path.exists() {
        return Err("源路径不存在".into());
    }
    if is_reparse(&source_path) {
        return Err("源路径是链接/junction，已搬过或不可搬".into());
    }
    let md = fs::symlink_metadata(&source_path).map_err(|e| e.to_string())?;
    let kind = if md.is_dir() { "dir" } else { "file" };
    let destination = dest_for(&source_norm, dest_root);
    let dest_path = PathBuf::from(&destination);
    let dest_exists = dest_path.exists();
    if dest_exists {
        if !resume {
            return Err(format!("目标已存在：{destination}"));
        }
        if is_reparse(&dest_path) {
            return Err("D 盘同名目标是链接/junction，拒绝继续搬运".into());
        }
        let dest_md = fs::symlink_metadata(&dest_path).map_err(|e| e.to_string())?;
        let type_matches =
            (kind == "dir" && dest_md.is_dir()) || (kind == "file" && dest_md.is_file());
        if !type_matches {
            return Err("D 盘同名目标的类型与源不一致，拒绝继续搬运".into());
        }
    }
    on_phase("analyzing");
    let (bytes, files) = walk_stats(&source_path)?;
    let existing_bytes = if dest_exists {
        walk_stats(&dest_path).map(|(bytes, _)| bytes).unwrap_or(0)
    } else {
        0
    };
    let needed_bytes = bytes.saturating_sub(existing_bytes);
    if let Some((free_gb, _, _)) = telemetry::disk_stats("D:/") {
        let free_bytes = (free_gb * 1_073_741_824.0) as u64;
        if free_bytes < needed_bytes.saturating_add(FREE_MARGIN_BYTES) {
            return Err(format!(
                "D 盘空间不足：需要至少 {}，当前空闲 {}",
                format_size(needed_bytes.saturating_add(FREE_MARGIN_BYTES)),
                format_size(free_bytes)
            ));
        }
    } else {
        return Err("D 盘不可用".into());
    }

    if let Some(parent) = dest_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    on_phase("copying");
    if kind == "dir" {
        fs::create_dir_all(&dest_path).map_err(|e| e.to_string())?;
        robocopy(&source_path, &dest_path)?;
    } else {
        fs::copy(&source_path, &dest_path).map_err(|e| e.to_string())?;
    }

    on_phase("verifying");
    let (dest_bytes, dest_files) = walk_stats(&dest_path)?;
    if dest_bytes < bytes || dest_files < files {
        let _ = if dest_path.is_dir() {
            fs::remove_dir_all(&dest_path)
        } else {
            fs::remove_file(&dest_path)
        };
        return Err(format!(
            "复制校验失败：源 {} / {} 个文件，目标 {} / {} 个文件；源已保留",
            format_size(bytes),
            files,
            format_size(dest_bytes),
            dest_files
        ));
    }

    let entry = MigrationEntry {
        source: source_norm.clone(),
        destination,
        kind: kind.into(),
        size_bytes: bytes,
        files,
        moved_at: now_secs(),
        junction: false,
        status: "copying".into(),
        staged_source: None,
        delete_state: DeleteState::None,
        last_error: None,
    };
    let mut manifest = load_manifest(dest_root);
    manifest.entries.retain(|item| item.source != entry.source);
    manifest.entries.push(entry.clone());
    save_manifest(dest_root, &manifest)?;

    commit_staged_move(
        &source_path,
        &dest_path,
        entry,
        dest_root,
        kind == "dir" && make_junction,
        on_phase,
    )
}

/// 复制已校验通过后的提交阶段：改名 -> junction -> 落盘 -> 后台删残留。
///
/// 关键保证：任何失败都至少保留一份完整数据；改名失败时源一个文件都不会删。
fn commit_staged_move(
    source_path: &Path,
    dest_path: &Path,
    entry: MigrationEntry,
    dest_root: &Path,
    make_junction: bool,
    on_phase: &dyn Fn(&str),
) -> Result<MigrationEntry, String> {
    // 1) 先把源整体改名（同父目录 => 同卷、原子）。被打开的文件不会阻止父目录改名；
    //    只有源目录本身被占用（cwd / 不共享删除的句柄）才会失败，此时一个文件都不会删。
    on_phase("deleting");
    let staged = staged_path(source_path);
    let staged_norm = norm_path(&staged);
    if let Err(error) = fs::rename(source_path, &staged) {
        let message = format!(
            "C 盘源目录正被占用，未做任何删除；请关闭 IDE / dev server / 终端后重试（{error}）"
        );
        let mut manifest = load_manifest(dest_root);
        if let Some(item) = manifest
            .entries
            .iter_mut()
            .find(|item| item.source == entry.source)
        {
            item.status = "copied".into();
            item.last_error = Some(message.clone());
        }
        let _ = save_manifest(dest_root, &manifest);
        return Err(message);
    }

    // 2) 原路径已空出：建 junction；失败则把源改名回来，保证用户路径不丢。
    let mut junction_ok = false;
    if make_junction {
        on_phase("junction");
        junction_ok = create_junction(source_path, dest_path);
        if !junction_ok {
            let rollback = fs::rename(&staged, source_path);
            let message = if rollback.is_ok() {
                "建立 junction 失败，已回滚改名；C 盘源完整保留".to_string()
            } else {
                format!(
                    "建立 junction 失败，且改名回滚失败；数据在 {staged_norm}（D 盘副本也完整）"
                )
            };
            let mut manifest = load_manifest(dest_root);
            if let Some(item) = manifest
                .entries
                .iter_mut()
                .find(|item| item.source == entry.source)
            {
                item.status = "copied".into();
                item.last_error = Some(message.clone());
                if rollback.is_ok() {
                    item.staged_source = None;
                    item.delete_state = DeleteState::None;
                } else {
                    item.staged_source = Some(staged_norm.clone());
                    item.delete_state = DeleteState::Pending;
                }
            }
            let _ = save_manifest(dest_root, &manifest);
            return Err(message);
        }
    }
    if junction_ok {
        let home = norm_path(&home_dir());
        if let Some(guid) = known_folder_for(&entry.source, &home) {
            if set_known_folder(&entry.destination, guid) {
                logging::log(&format!(
                    "migrate: 系统默认目录已指向 {}",
                    entry.destination
                ));
            } else {
                logging::log(&format!(
                    "migrate: 设置系统默认目录失败 {}",
                    entry.destination
                ));
            }
        }
    }

    // 3) 先把 moved + staged 记录落盘（防止随进程崩溃丢失残留位置），再 best-effort 删除。
    let mut manifest = load_manifest(dest_root);
    if let Some(item) = manifest
        .entries
        .iter_mut()
        .find(|item| item.source == entry.source)
    {
        item.status = "moved".into();
        item.junction = junction_ok;
        item.staged_source = Some(staged_norm.clone());
        item.delete_state = DeleteState::Pending;
        item.last_error = None;
    }
    save_manifest(dest_root, &manifest)?;

    let cleaned = delete_path(&staged);
    let mut manifest = load_manifest(dest_root);
    if let Some(item) = manifest
        .entries
        .iter_mut()
        .find(|item| item.source == entry.source)
    {
        item.delete_state = if cleaned {
            DeleteState::Done
        } else {
            DeleteState::Pending
        };
        item.staged_source = if cleaned {
            None
        } else {
            Some(staged_norm.clone())
        };
    }
    let _ = save_manifest(dest_root, &manifest);

    let mut done = entry;
    done.status = "moved".into();
    done.junction = junction_ok;
    done.staged_source = if cleaned {
        None
    } else {
        Some(staged_norm)
    };
    done.delete_state = if cleaned {
        DeleteState::Done
    } else {
        DeleteState::Pending
    };
    done.last_error = None;
    logging::log(&format!(
        "migrate: 已搬 {} -> {}（{} / {} 个文件，junction={}，staged={}）",
        done.source,
        done.destination,
        format_size(done.size_bytes),
        done.files,
        done.junction,
        if cleaned { "cleaned" } else { "pending" }
    ));
    Ok(done)
}

pub(crate) fn move_candidates(
    sources: Vec<String>,
    resume: bool,
) -> Result<MigrationMoveResult, String> {
    if sources.is_empty() {
        return Err("没有选择要搬的目录".into());
    }
    if MIGRATION_RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err("已有搬家任务在进行，请等它完成".into());
    }
    let _guard = MigrationGuard;
    let dest_root = PathBuf::from(DEST_ROOT);
    fs::create_dir_all(&dest_root).map_err(|e| format!("创建 D 盘目录失败：{e}"))?;
    let dest_free_gb = telemetry::disk_stats("D:/")
        .map(|(free, _, _)| free)
        .unwrap_or(0.0);
    crate::progress::migration_begin(&sources, dest_free_gb);
    let mut moved = Vec::new();
    let mut failed = Vec::new();
    let mut freed_bytes = 0u64;
    for (index, source) in sources.iter().enumerate() {
        crate::progress::migration_set_item(index + 1, source, 0);
        let normalized = match canonical_source(source) {
            Ok(path) => path,
            Err(error) => {
                failed.push(MigrationFailure {
                    source: source.clone(),
                    error,
                });
                continue;
            }
        };
        if !allowed_source(&normalized) {
            failed.push(MigrationFailure {
                source: normalized,
                error: "不在允许搬家的白名单内".into(),
            });
            continue;
        }
        match move_one(&normalized, &dest_root, true, resume, &|phase| {
            crate::progress::migration_report_phase(phase)
        }) {
            Ok(entry) => {
                freed_bytes = freed_bytes.saturating_add(entry.size_bytes);
                moved.push(entry);
            }
            Err(error) => failed.push(MigrationFailure {
                source: normalized,
                error,
            }),
        }
    }
    crate::progress::migration_finish();
    Ok(MigrationMoveResult {
        dest_root: norm_path(&dest_root),
        freed_bytes,
        moved,
        failed,
    })
}

fn undo_one(source: &str, dest_root: &Path) -> Result<MigrationEntry, String> {
    let normalized = norm_path(Path::new(source));
    let mut manifest = load_manifest(&dest_root);
    let entry = manifest
        .entries
        .iter()
        .find(|item| item.source == normalized && item.status == "moved")
        .cloned()
        .ok_or("没有找到可撤销的搬家记录")?;
    let source_path = PathBuf::from(&entry.source);
    let dest_path = PathBuf::from(&entry.destination);
    if !dest_path.exists() {
        return Err("D 盘目标不存在，无法撤销".into());
    }
    if source_path.exists() {
        if is_reparse(&source_path) {
            remove_junction(&source_path)?;
        } else {
            let (bytes, files) = walk_stats(&source_path)?;
            if bytes > 0 || files > 0 {
                return Err("源路径已有新内容，拒绝覆盖；请先手动处理".into());
            }
            let _ = fs::remove_dir(&source_path);
        }
    }
    if entry.kind == "dir" {
        if let Some(parent) = source_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        robocopy(&dest_path, &source_path)?;
    } else {
        if let Some(parent) = source_path.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::copy(&dest_path, &source_path).map_err(|e| e.to_string())?;
    }
    let (source_bytes, source_files) = walk_stats(&source_path)?;
    if source_bytes < entry.size_bytes || source_files < entry.files {
        return Err("撤销复制校验失败；D 盘副本已保留".into());
    }
    if entry.kind == "dir" {
        fs::remove_dir_all(&dest_path).map_err(|e| e.to_string())?;
    } else {
        fs::remove_file(&dest_path).map_err(|e| e.to_string())?;
    }
    if entry.kind == "dir" {
        let home = norm_path(&home_dir());
        if let Some(guid) = known_folder_for(&entry.source, &home) {
            let _ = set_known_folder(&entry.source, guid);
        }
    }
    if let Some(staged) = entry.staged_source.clone() {
        if Path::new(&staged).exists() {
            logging::log(&format!(
                "migrate: 撤销完成；C 盘残留 {} 未删除，确认后可手动清理",
                staged
            ));
        }
    }
    if let Some(item) = manifest
        .entries
        .iter_mut()
        .find(|item| item.source == normalized)
    {
        item.status = "undone".into();
        // 撤销以 D 副本为准；残留目录只提示、不自动删除。
        item.staged_source = None;
        item.delete_state = DeleteState::None;
        item.last_error = None;
    }
    save_manifest(&dest_root, &manifest)?;
    logging::log(&format!("migrate: 已撤销 {} 的搬家", normalized));
    let mut done = entry;
    done.status = "undone".into();
    Ok(done)
}

pub(crate) fn undo_migration(source: &str) -> Result<MigrationEntry, String> {
    undo_one(source, &PathBuf::from(DEST_ROOT))
}

#[tauri::command]
pub fn migration_candidates() -> Result<MigrationScan, String> {
    let (free, _, _) = telemetry::disk_stats("D:/").ok_or("D 盘不可用")?;
    let dest_root = PathBuf::from(DEST_ROOT);
    fs::create_dir_all(&dest_root).map_err(|e| format!("创建 D 盘目录失败：{e}"))?;
    let snapshot = crate::disk_map::fresh_snapshot(&paths::data_root(), 24 * 3600)
        .ok_or("后台磁盘地图还没准备好，等奕舒空闲时扫完再试")?;
    let current_exe = std::env::current_exe()
        .map(|path| norm_path(&path).to_lowercase())
        .unwrap_or_default();
    let candidates: Vec<MigrationCandidate> =
        candidates_from_snapshot(&snapshot, &home_dir(), &dest_root)
        .into_iter()
        .filter(|item| {
            let path = Path::new(&item.source);
            let source_lower = item.source.to_lowercase();
            let running_from_here = !current_exe.is_empty()
                && (current_exe == source_lower
                    || current_exe.starts_with(&format!("{source_lower}/")));
            path.exists() && !is_reparse(path) && !running_from_here
        })
        .collect();
    let suggestions = suggestions_from_snapshot(&snapshot, &home_dir());
    let entries = load_manifest(&dest_root)
        .entries
        .into_iter()
        .filter(|entry| entry.status == "moved" || entry.status == "copied")
        .collect();
    logging::log(&format!(
        "migrate: 候选 {} 项（可搬 {} / 被占用 {}），建议 {} 项",
        candidates.len(),
        candidates
            .iter()
            .filter(|item| item.blocked.is_none())
            .count(),
        candidates
            .iter()
            .filter(|item| item.blocked.is_some())
            .count(),
        suggestions.len()
    ));
    Ok(MigrationScan {
        dest_root: norm_path(&dest_root),
        dest_free_gb: free,
        candidates,
        suggestions,
        entries,
    })
}

#[derive(Debug, Serialize)]
pub struct MigrationSummary {
    pub count: usize,
    pub total_bytes: u64,
    pub dest_free_gb: f64,
    pub blocked_count: usize,
    pub suggestion_count: usize,
}

#[tauri::command]
pub fn migration_summary() -> Result<MigrationSummary, String> {
    let scan = migration_candidates()?;
    let movable: Vec<&MigrationCandidate> = scan
        .candidates
        .iter()
        .filter(|item| item.blocked.is_none())
        .collect();
    Ok(MigrationSummary {
        count: movable.len(),
        total_bytes: movable
            .iter()
            .map(|item| item.size_bytes)
            .fold(0u64, |a, b| a.saturating_add(b)),
        dest_free_gb: scan.dest_free_gb,
        blocked_count: scan
            .candidates
            .iter()
            .filter(|item| item.blocked.is_some())
            .count(),
        suggestion_count: scan.suggestions.len(),
    })
}

/// 完成 copied 状态的搬家：D 盘副本已完整，只差删除 C 盘源并建 junction。
pub(crate) fn complete_migration(source: &str) -> Result<MigrationEntry, String> {
    complete_one(source, &PathBuf::from(DEST_ROOT))
}

fn complete_one(source: &str, dest_root: &Path) -> Result<MigrationEntry, String> {
    let normalized = norm_path(Path::new(source));
    let manifest = load_manifest(dest_root);
    let entry = manifest
        .entries
        .iter()
        .find(|item| item.source == normalized && item.status == "copied")
        .cloned()
        .ok_or("没有找到可完成的 copied 记录")?;
    let expected = dest_for(&normalized, dest_root);
    if entry.destination != expected {
        return Err("manifest 目标不在搬家目录内，拒绝操作".into());
    }
    let source_path = PathBuf::from(&entry.source);
    let dest_path = PathBuf::from(&entry.destination);
    if !source_path.exists() {
        return Err("C 盘源不存在，无法完成搬运".into());
    }
    if is_reparse(&source_path) {
        return Err("源路径已是 junction，不需要再完成".into());
    }
    if !dest_path.exists() {
        return Err("D 盘副本不存在，请重新继续搬运".into());
    }
    if is_reparse(&dest_path) {
        return Err("D 盘副本是链接/junction，拒绝操作".into());
    }

    // 基线校验：以 manifest 记录的原始 size/files 为准（当前源可能已被部分删除）。
    let (dest_bytes, dest_files) = walk_stats(&dest_path)?;
    if dest_bytes < entry.size_bytes || dest_files < entry.files {
        return Err(format!(
            "D 盘副本不完整（原始 {} / {} 个文件，当前 {} / {} 个文件）；源已保留，请先恢复或继续搬运",
            format_size(entry.size_bytes),
            entry.files,
            format_size(dest_bytes),
            dest_files
        ));
    }

    // 安全提交：改名 -> junction（失败回滚）-> 落盘 -> 后台删残留。
    let make_junction = entry.kind == "dir";
    commit_staged_move(
        &source_path,
        &dest_path,
        entry,
        dest_root,
        make_junction,
        &|_| {},
    )
}

#[tauri::command]
pub async fn complete_migration_entry(source: String) -> Result<MigrationEntry, String> {
    tauri::async_runtime::spawn_blocking(move || complete_migration(&source))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn move_migration_candidates(sources: Vec<String>) -> Result<MigrationMoveResult, String> {
    let joined = tauri::async_runtime::spawn_blocking(move || move_candidates(sources, false)).await;
    match joined {
        Ok(result) => result.map_err(|error| {
            crate::progress::migration_fail(&error);
            error
        }),
        Err(error) => {
            let message = error.to_string();
            crate::progress::migration_fail(&message);
            Err(message)
        }
    }
}

/// 继续搬运：目标目录已存在（上次中断的副本），补全缺失文件后校验、删源、建 junction。
#[tauri::command]
pub async fn resume_migration_candidates(
    sources: Vec<String>,
) -> Result<MigrationMoveResult, String> {
    let joined = tauri::async_runtime::spawn_blocking(move || move_candidates(sources, true)).await;
    match joined {
        Ok(result) => result.map_err(|error| {
            crate::progress::migration_fail(&error);
            error
        }),
        Err(error) => {
            let message = error.to_string();
            crate::progress::migration_fail(&message);
            Err(message)
        }
    }
}

#[tauri::command]
pub async fn undo_migration_move(source: String) -> Result<MigrationEntry, String> {
    tauri::async_runtime::spawn_blocking(move || undo_migration(&source))
        .await
        .map_err(|e| e.to_string())?
}

/// 复制成功但源删除失败时，允许用户清理 D 盘那份重复副本；源必须完整存在。
pub(crate) fn discard_copy(source: &str, dest_root: &Path) -> Result<String, String> {
    let normalized = norm_path(Path::new(source));
    let mut manifest = load_manifest(dest_root);
    let entry = manifest
        .entries
        .iter()
        .find(|item| item.source == normalized && item.status == "copied")
        .cloned()
        .ok_or("没有找到可清理的副本记录")?;
    let source_path = PathBuf::from(&entry.source);
    let dest_path = PathBuf::from(&entry.destination);
    if !source_path.exists() || is_reparse(&source_path) {
        return Err("源路径不完整或已是 junction，拒绝清理 D 盘副本".into());
    }
    // 基线校验：源必须相对 manifest 原始记录完整，否则删 D 副本会丢数据。
    let (source_bytes, source_files) = walk_stats(&source_path)?;
    if source_bytes < entry.size_bytes || source_files < entry.files {
        return Err(format!(
            "源已不完整（原始 {} / {} 个文件，当前 {} / {} 个文件），删除 D 盘副本会丢数据",
            format_size(entry.size_bytes),
            entry.files,
            format_size(source_bytes),
            source_files
        ));
    }
    if dest_path.exists() {
        if entry.kind == "dir" {
            fs::remove_dir_all(&dest_path).map_err(|e| format!("清理副本失败：{e}"))?;
        } else {
            fs::remove_file(&dest_path).map_err(|e| format!("清理副本失败：{e}"))?;
        }
    }
    manifest.entries.retain(|item| item.source != normalized);
    save_manifest(dest_root, &manifest)?;
    logging::log(&format!("migrate: 已清理 D 盘重复副本 {}", normalized));
    Ok("已清理 D 盘副本；C 盘源保留".into())
}

#[tauri::command]
pub async fn discard_migration_copy(source: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        discard_copy(&source, &PathBuf::from(DEST_ROOT))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "yishu-migrate-{tag}-{}-{}",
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
        fs::write(path, vec![0u8; size]).unwrap();
    }

    #[cfg(windows)]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            sa: *mut std::ffi::c_void,
            disposition: u32,
            flags: u32,
            template: *mut std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }

    /// 以「不共享删除」的方式打开目录，模拟 cwd/目录句柄占用：会阻止 rename/删除。
    #[cfg(windows)]
    fn lock_directory(path: &Path) -> *mut std::ffi::c_void {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                0x0001_0000, // DELETE
                0,            // share = 0
                std::ptr::null_mut(),
                3,           // OPEN_EXISTING
                0x0200_0000, // FILE_FLAG_BACKUP_SEMANTICS（目录）
                std::ptr::null_mut(),
            )
        };
        assert!(!handle.is_null(), "lock directory failed");
        handle
    }

    #[cfg(windows)]
    fn unlock_directory(handle: *mut std::ffi::c_void) {
        unsafe {
            CloseHandle(handle);
        }
    }

    #[cfg(windows)]
    fn lock_file(path: &Path) -> fs::File {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    fn staged_entry(source: &str, destination: &str, status: &str) -> MigrationEntry {
        MigrationEntry {
            source: source.into(),
            destination: destination.into(),
            kind: "dir".into(),
            size_bytes: 100,
            files: 1,
            moved_at: now_secs(),
            junction: false,
            status: status.into(),
            staged_source: None,
            delete_state: DeleteState::None,
            last_error: None,
        }
    }

    #[test]
    fn maps_destination_under_moved_c() {
        let root = Path::new("D:/YishuPulse/Moved");
        assert_eq!(
            dest_for("C:/Users/Administrator/workspace", root),
            "D:/YishuPulse/Moved/C/Users/Administrator/workspace"
        );
        assert_eq!(
            dest_for("C:\\Users\\Administrator\\Downloads", root),
            "D:/YishuPulse/Moved/C/Users/Administrator/Downloads"
        );
    }

    #[test]
    fn only_whitelisted_user_paths_are_allowed() {
        let home = norm_path(&home_dir());
        assert!(allowed_under(&format!("{home}/workspace"), &home));
        assert!(allowed_under(&format!("{home}/Downloads/a.zip"), &home));
        assert!(allowed_under(
            &format!("{home}/YishuPulse/desktop/src-tauri/target"),
            &home
        ));
        assert!(!allowed_under("C:/Windows/System32", &home));
        assert!(!allowed_under("C:/Program Files/Google", &home));
        assert!(!allowed_under(&format!("{home}/AppData/Roaming/foo"), &home));
        assert!(!allowed_under(&format!("{home}/AppData/Local/Packages/foo"), &home));
    }

    #[test]
    fn move_and_undo_directory_round_trip() {
        let root = temp_root("roundtrip");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        write_file(&source.join("sub/b.bin"), 200);
        let source_str = norm_path(&source);
        let entry = move_one(&source_str, &dest_root, false, false, &|_| {}).unwrap();
        assert!(!source.exists());
        assert!(Path::new(&entry.destination).join("a.txt").is_file());
        assert_eq!(entry.size_bytes, 300);
        assert_eq!(entry.files, 2);
        let manifest = load_manifest(&dest_root);
        assert_eq!(manifest.entries[0].status, "moved");

        let undone = undo_one(&source_str, &dest_root).unwrap();
        assert_eq!(undone.status, "undone");
        assert!(source.join("a.txt").is_file());
        assert!(source.join("sub/b.bin").is_file());
        assert!(!Path::new(&entry.destination).exists());
        let manifest = load_manifest(&dest_root);
        assert_eq!(manifest.entries[0].status, "undone");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn resume_fills_missing_files_and_moves_source() {
        let root = temp_root("resume");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        write_file(&source.join("b.txt"), 200);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        // 模拟上次中断留下的部分副本 + 一个额外旧文件
        write_file(&Path::new(&destination).join("a.txt"), 100);
        write_file(&Path::new(&destination).join("stale.txt"), 50);

        let entry = move_one(&source_str, &dest_root, false, true, &|_| {}).unwrap();
        assert!(!source.exists(), "校验通过后应删除 C 盘源");
        let dest = Path::new(&entry.destination);
        assert!(dest.join("a.txt").is_file());
        assert!(dest.join("b.txt").is_file());
        assert!(
            dest.join("stale.txt").is_file(),
            "继续搬运不应删除 D 盘已有文件"
        );
        assert_eq!(entry.status, "moved");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn move_refuses_existing_destination_without_resume() {
        let root = temp_root("no-resume");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);

        let error = move_one(&source_str, &dest_root, false, false, &|_| {}).unwrap_err();
        assert!(error.contains("目标已存在"));
        assert!(source.join("a.txt").is_file());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn completes_copied_entry_and_creates_junction() {
        let root = temp_root("complete");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);

        let mut manifest = Manifest::default();
        manifest.entries.push(MigrationEntry {
            source: source_str.clone(),
            destination: destination.clone(),
            kind: "dir".into(),
            size_bytes: 100,
            files: 1,
            moved_at: now_secs(),
            junction: false,
            status: "copied".into(),
            staged_source: None,
            delete_state: DeleteState::None,
            last_error: None,
        });
        save_manifest(&dest_root, &manifest).unwrap();

        let done = complete_one(&source_str, &dest_root).unwrap();
        assert_eq!(done.status, "moved");
        assert!(is_reparse(&source), "应为 C 盘源建立 junction");
        assert!(Path::new(&destination).join("a.txt").is_file());

        remove_junction(&source).unwrap();
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn complete_refuses_incomplete_destination() {
        let root = temp_root("complete-incomplete");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        write_file(&source.join("b.txt"), 100);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);

        let mut manifest = Manifest::default();
        manifest.entries.push(MigrationEntry {
            source: source_str.clone(),
            destination,
            kind: "dir".into(),
            size_bytes: 200,
            files: 2,
            moved_at: now_secs(),
            junction: false,
            status: "copied".into(),
            staged_source: None,
            delete_state: DeleteState::None,
            last_error: None,
        });
        save_manifest(&dest_root, &manifest).unwrap();

        let error = complete_one(&source_str, &dest_root).unwrap_err();
        assert!(error.contains("不完整"));
        assert!(source.join("a.txt").is_file(), "失败时源必须保留");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(windows)]
    fn locked_source_dir_keeps_both_copies_intact() {
        let root = temp_root("locked-dir");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        write_file(&source.join("sub/b.bin"), 200);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);
        write_file(&Path::new(&destination).join("sub/b.bin"), 200);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "copying");
        entry.size_bytes = 300;
        entry.files = 2;
        manifest.entries.push(entry.clone());
        save_manifest(&dest_root, &manifest).unwrap();

        let handle = lock_directory(&source);
        let error = commit_staged_move(
            &source,
            Path::new(&destination),
            entry,
            &dest_root,
            true,
            &|_| {},
        )
        .unwrap_err();
        unlock_directory(handle);

        assert!(error.contains("占用"), "error={error}");
        assert!(source.join("a.txt").is_file());
        assert!(source.join("sub/b.bin").is_file());
        assert!(
            Path::new(&destination).join("a.txt").is_file(),
            "D 副本必须完整保留"
        );
        let loaded = load_manifest(&dest_root);
        let saved = loaded
            .entries
            .iter()
            .find(|item| item.source == source_str)
            .unwrap();
        assert_eq!(saved.status, "copied");
        assert!(saved
            .last_error
            .as_deref()
            .unwrap_or("")
            .contains("占用"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(windows)]
    fn locked_file_inside_source_aborts_before_any_delete() {
        let root = temp_root("locked-file");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("locked.bin"), 100);
        write_file(&source.join("ok.txt"), 50);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("locked.bin"), 100);
        write_file(&Path::new(&destination).join("ok.txt"), 50);

        let mut manifest = Manifest::default();
        manifest
            .entries
            .push(staged_entry(&source_str, &destination, "copying"));
        save_manifest(&dest_root, &manifest).unwrap();

        // 文件以 share_mode(0) 打开时，Windows 连父目录 rename 都会拒绝；
        // 这正是设计要的：提前失败，源与目标都不允许被部分删除。
        let guard = lock_file(&source.join("locked.bin"));
        let error = commit_staged_move(
            &source,
            Path::new(&destination),
            staged_entry(&source_str, &destination, "copying"),
            &dest_root,
            true,
            &|_| {},
        )
        .unwrap_err();
        drop(guard);

        assert!(error.contains("占用"), "error={error}");
        assert!(source.join("locked.bin").is_file());
        assert!(source.join("ok.txt").is_file());
        assert!(!is_reparse(&source), "失败时不应留下 junction");
        assert!(Path::new(&destination).join("ok.txt").is_file());
        let loaded = load_manifest(&dest_root);
        let saved = loaded
            .entries
            .iter()
            .find(|item| item.source == source_str)
            .unwrap();
        assert_eq!(saved.status, "copied");
        assert!(saved.staged_source.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    #[cfg(windows)]
    fn retry_pending_cleanup_deletes_staged_after_unlock() {
        let root = temp_root("retry-staged");
        let source = root.join("source");
        let dest_root = root.join("dest");
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        fs::create_dir_all(&destination).unwrap();
        let staged = root.join("source.yishu-deleting-1");
        write_file(&staged.join("locked.bin"), 100);
        write_file(&staged.join("ok.txt"), 10);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "moved");
        entry.staged_source = Some(norm_path(&staged));
        entry.delete_state = DeleteState::Pending;
        manifest.entries.push(entry);
        save_manifest(&dest_root, &manifest).unwrap();

        let guard = lock_file(&staged.join("locked.bin"));
        retry_pending_cleanups_in(&dest_root);
        assert!(staged.join("locked.bin").exists(), "占用时不能删掉");
        let loaded = load_manifest(&dest_root);
        assert_eq!(loaded.entries[0].delete_state, DeleteState::Pending);

        drop(guard);
        retry_pending_cleanups_in(&dest_root);
        assert!(!staged.exists(), "解锁后应清掉残留");
        let loaded = load_manifest(&dest_root);
        assert_eq!(loaded.entries[0].delete_state, DeleteState::Done);
        assert!(loaded.entries[0].staged_source.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn retry_rejects_staged_path_outside_source_parent() {
        let root = temp_root("retry-outside");
        let source = root.join("source");
        let dest_root = root.join("dest");
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        fs::create_dir_all(&destination).unwrap();
        let other = root.join("other");
        let staged = other.join("source.yishu-deleting-1");
        write_file(&staged.join("keep.txt"), 10);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "moved");
        entry.staged_source = Some(norm_path(&staged));
        entry.delete_state = DeleteState::Pending;
        manifest.entries.push(entry);
        save_manifest(&dest_root, &manifest).unwrap();

        retry_pending_cleanups_in(&dest_root);
        assert!(staged.join("keep.txt").is_file(), "不在源父目录的路径不得删除");
        let loaded = load_manifest(&dest_root);
        assert_eq!(loaded.entries[0].delete_state, DeleteState::None);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn junction_failure_rolls_back_to_source() {
        let root = temp_root("junction-fail");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        // 非法目标名让 mklink 失败，验证改名回滚。
        let bad_destination = norm_path(&root.join("dest-bad<>"));

        let mut manifest = Manifest::default();
        manifest
            .entries
            .push(staged_entry(&source_str, &bad_destination, "copying"));
        save_manifest(&dest_root, &manifest).unwrap();

        let error = commit_staged_move(
            &source,
            Path::new(&bad_destination),
            staged_entry(&source_str, &bad_destination, "copying"),
            &dest_root,
            true,
            &|_| {},
        )
        .unwrap_err();

        assert!(error.contains("回滚"), "error={error}");
        assert!(source.join("a.txt").is_file(), "回滚后源必须完整");
        assert!(!is_reparse(&source));
        let loaded = load_manifest(&dest_root);
        assert_eq!(loaded.entries[0].status, "copied");
        assert!(loaded.entries[0].staged_source.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn complete_refuses_when_both_copies_lost_files() {
        let root = temp_root("complete-double-loss");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "copied");
        entry.size_bytes = 300;
        entry.files = 3;
        manifest.entries.push(entry);
        save_manifest(&dest_root, &manifest).unwrap();

        // 源与 D 都只剩 1 个文件；旧逻辑 dest >= source 会放过，新基线必须拒绝。
        let error = complete_one(&source_str, &dest_root).unwrap_err();
        assert!(error.contains("原始"), "error={error}");
        assert!(source.join("a.txt").is_file(), "失败时源必须保留");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn discard_copy_refuses_incomplete_source() {
        let root = temp_root("discard-incomplete");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "copied");
        entry.size_bytes = 300;
        entry.files = 3;
        manifest.entries.push(entry);
        save_manifest(&dest_root, &manifest).unwrap();

        let error = discard_copy(&source_str, &dest_root).unwrap_err();
        assert!(error.contains("会丢数据"), "error={error}");
        assert!(Path::new(&destination).exists(), "D 副本不能被删");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn undo_keeps_staged_leftover() {
        let root = temp_root("undo-staged");
        let source = root.join("source");
        let dest_root = root.join("dest");
        let source_str = norm_path(&source);
        let destination = dest_for(&source_str, &dest_root);
        write_file(&Path::new(&destination).join("a.txt"), 100);
        let staged = root.join("source.yishu-deleting-123");
        write_file(&staged.join("leftover.txt"), 10);

        let mut manifest = Manifest::default();
        let mut entry = staged_entry(&source_str, &destination, "moved");
        entry.junction = true;
        entry.staged_source = Some(norm_path(&staged));
        entry.delete_state = DeleteState::Pending;
        manifest.entries.push(entry);
        save_manifest(&dest_root, &manifest).unwrap();
        assert!(create_junction(&source, Path::new(&destination)));

        let undone = undo_one(&source_str, &dest_root).unwrap();
        assert_eq!(undone.status, "undone");
        assert!(source.join("a.txt").is_file());
        assert!(staged.join("leftover.txt").is_file(), "残留不自动删除");
        let loaded = load_manifest(&dest_root);
        assert_eq!(loaded.entries[0].status, "undone");
        assert!(loaded.entries[0].staged_source.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn move_one_reports_phases_in_order() {
        use std::sync::Mutex;

        let root = temp_root("phases");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let phases = Mutex::new(Vec::new());
        let entry = move_one(&source_str, &dest_root, false, false, &|phase| {
            phases.lock().unwrap().push(phase.to_string());
        })
        .unwrap();
        assert_eq!(
            phases.into_inner().unwrap(),
            vec!["analyzing", "copying", "verifying", "deleting"]
        );
        assert_eq!(entry.status, "moved");
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn candidates_skip_system_and_dedupe_children() {
        let root = temp_root("candidates");
        let home = root.join("home");
        let dest = root.join("dest");
        fs::create_dir_all(home.join("workspace/project")).unwrap();
        let snapshot = Snapshot {
            dirs: vec![
                crate::disk_map::DirEntry {
                    path: norm_path(&home.join("workspace")),
                    bytes: 5 * 1024 * 1024 * 1024,
                    files: 10,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
                crate::disk_map::DirEntry {
                    path: "C:/Windows/System32".into(),
                    bytes: 9 * 1024 * 1024 * 1024,
                    files: 10,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
            ],
            files: vec![
                crate::disk_map::FileEntry {
                    path: norm_path(&home.join("workspace/project/big.bin")),
                    bytes: 3 * 1024 * 1024 * 1024,
                    modified: 0,
                },
                crate::disk_map::FileEntry {
                    path: norm_path(&home.join("Downloads/movie.mkv")),
                    bytes: 3 * 1024 * 1024 * 1024,
                    modified: 0,
                },
            ],
            ..Default::default()
        };
        let candidates = candidates_from_snapshot(&snapshot, &home, &dest);
        let workspace = candidates
            .iter()
            .find(|c| c.source.ends_with("/workspace"))
            .unwrap();
        assert_eq!(workspace.kind, "dir");
        assert!(candidates.iter().all(|c| !c.source.contains("Windows")));
        // workspace 内部的大文件被父目录候选去重；Downloads 里的大文件保留。
        assert!(candidates
            .iter()
            .all(|c| !c.source.ends_with("big.bin")));
        assert!(candidates
            .iter()
            .any(|c| c.source.ends_with("movie.mkv")));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn blocked_candidate_is_surfaced_when_destination_exists() {
        let root = temp_root("blocked");
        let home = root.join("home");
        let dest = root.join("dest");
        fs::create_dir_all(home.join("workspace")).unwrap();
        let source = norm_path(&home.join("workspace"));
        let destination = dest_for(&source, &dest);
        fs::create_dir_all(&destination).unwrap();
        let snapshot = Snapshot {
            dirs: vec![crate::disk_map::DirEntry {
                path: source.clone(),
                bytes: 2 * 1024 * 1024 * 1024,
                files: 1,
                recent_bytes: 0,
                newest_secs: 0,
            }],
            ..Default::default()
        };
        let candidates = candidates_from_snapshot(&snapshot, &home, &dest);
        let workspace = candidates
            .iter()
            .find(|item| item.source == source)
            .expect("目标已存在时 workspace 也应出现在候选里");
        assert!(workspace.blocked.is_some());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn suggestions_cover_system_manual_and_keep_items() {
        let root = temp_root("suggestions");
        let home = root.join("home");
        let home_norm = norm_path(&home);
        let snapshot = Snapshot {
            dirs: vec![
                crate::disk_map::DirEntry {
                    path: format!("{home_norm}/AppData/Local"),
                    bytes: 20 * 1024 * 1024 * 1024,
                    files: 1,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
                crate::disk_map::DirEntry {
                    path: format!("{home_norm}/.llmwiki"),
                    bytes: 2 * 1024 * 1024 * 1024,
                    files: 1,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
                crate::disk_map::DirEntry {
                    path: format!("{home_norm}/workspace/star-cloud/.claude/worktrees"),
                    bytes: 5 * 1024 * 1024 * 1024,
                    files: 1,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
                crate::disk_map::DirEntry {
                    path: "C:/Windows/WinSxS".into(),
                    bytes: 8 * 1024 * 1024 * 1024,
                    files: 1,
                    recent_bytes: 0,
                    newest_secs: 0,
                },
            ],
            files: vec![
                crate::disk_map::FileEntry {
                    path: "C:/pagefile.sys".into(),
                    bytes: 40 * 1024 * 1024 * 1024,
                    modified: 0,
                },
                crate::disk_map::FileEntry {
                    path: format!("{home_norm}/AppData/Local/wsl/{{guid}}/ext4.vhdx"),
                    bytes: 8 * 1024 * 1024 * 1024,
                    modified: 0,
                },
                crate::disk_map::FileEntry {
                    path: format!(
                        "{home_norm}/AppData/Local/Docker/wsl/disk/docker_data.vhdx"
                    ),
                    bytes: 5 * 1024 * 1024 * 1024,
                    modified: 0,
                },
            ],
            ..Default::default()
        };
        let suggestions = suggestions_from_snapshot(&snapshot, &home);
        for id in [
            "pagefile",
            "wsl",
            "docker",
            "winsxs",
            "worktrees",
            "appdata-local",
        ] {
            assert!(
                suggestions.iter().any(|item| item.id == id),
                "缺少建议 {id}"
            );
        }
        let winsxs = suggestions
            .iter()
            .find(|item| item.id == "winsxs")
            .unwrap();
        assert_eq!(winsxs.operation, "cleanup_winsxs");
        let pagefile = suggestions
            .iter()
            .find(|item| item.id == "pagefile")
            .unwrap();
        assert!(
            pagefile.operation.is_empty(),
            "pagefile 暂不自动执行，只给步骤"
        );
        let appdata = suggestions
            .iter()
            .find(|item| item.id == "appdata-local")
            .unwrap();
        assert_eq!(appdata.kind, "keep");
        assert!(suggestions
            .windows(2)
            .all(|pair| pair[0].size_bytes >= pair[1].size_bytes));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn junction_points_back_to_destination() {
        let root = temp_root("junction");
        let source = root.join("source");
        let dest_root = root.join("dest");
        write_file(&source.join("a.txt"), 100);
        let source_str = norm_path(&source);
        let entry = move_one(&source_str, &dest_root, true, false, &|_| {}).unwrap();
        assert!(entry.junction);
        assert!(is_reparse(&source));
        remove_junction(&source).unwrap();
        assert!(!source.exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_reads_old_entries_without_new_fields() {
        let root = temp_root("old-manifest");
        let json = r#"{"entries":[{"source":"C:/Users/x/Downloads","destination":"D:/YishuPulse/Moved/C/Users/x/Downloads","kind":"dir","size_bytes":10,"files":1,"moved_at":1,"junction":true,"status":"moved"}]}"#;
        fs::write(root.join("manifest.json"), json).unwrap();
        let loaded = load_manifest(&root);
        assert_eq!(loaded.entries.len(), 1);
        assert!(loaded.entries[0].staged_source.is_none());
        assert_eq!(loaded.entries[0].delete_state, DeleteState::None);
        assert!(loaded.entries[0].last_error.is_none());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn manifest_round_trip() {
        let root = temp_root("manifest");
        let mut manifest = Manifest::default();
        manifest.entries.push(MigrationEntry {
            source: "C:/Users/x/Downloads".into(),
            destination: "D:/YishuPulse/Moved/C/Users/x/Downloads".into(),
            kind: "dir".into(),
            size_bytes: 10,
            files: 1,
            moved_at: 1,
            junction: true,
            status: "moved".into(),
            staged_source: None,
            delete_state: DeleteState::None,
            last_error: None,
        });
        save_manifest(&root, &manifest).unwrap();
        save_manifest(&root, &manifest).unwrap();
        let loaded = load_manifest(&root);
        assert_eq!(loaded.entries.len(), 1);
        assert!(loaded.entries[0].junction);
        let _ = fs::remove_dir_all(&root);
    }
}

//! 代谢日志摘要与系统动作。日志格式与旧版 Update-Digest 保持一致。

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{conversation, paths, win32};

/// 解析 `logs/metabolize.log` 的一行：
/// `2026-12-02 08:44:12 | temp=1.0MB | pkg=0.0MB | archived=0 files`
pub fn parse_digest_line(line: &str) -> Option<String> {
    let parts: Vec<&str> = line.split('|').map(str::trim).collect();
    if parts.len() < 4 {
        return None;
    }
    let timestamp = parts[0];
    if timestamp.len() < 16 {
        return None;
    }
    let time_part = &timestamp[5..16]; // MM-DD HH:MM

    let temp_mb = parse_mb(parts[1].strip_prefix("temp=")?)?;
    let pkg_mb = parse_mb(parts[2].strip_prefix("pkg=")?)?;
    // 实际日志形如 `archived=0 files (0MB)`，files 后面还有尾巴，不能要求整串后缀匹配
    let archived_part = parts[3].strip_prefix("archived=")?.trim();
    let files_at = archived_part.find("files")?;
    let archived: u64 = archived_part[..files_at].trim().parse().ok()?;

    let total_mb = temp_mb + pkg_mb;
    let freed = if total_mb >= 1024.0 {
        format!("{:.2} GB", total_mb / 1024.0)
    } else {
        format!("{:.0} MB", total_mb)
    };
    Some(format!(
        "最近吐纳({time_part})：释放 {freed} · 归档 {archived} 项"
    ))
}

fn parse_mb(value: &str) -> Option<f64> {
    value.trim().strip_suffix("MB")?.trim().parse().ok()
}

pub fn last_digest(root: &std::path::Path) -> Option<String> {
    let path = root.join("logs").join("metabolize.log");
    let content = std::fs::read_to_string(path).ok()?;
    let line = content.lines().rev().find(|l| !l.trim().is_empty())?;
    parse_digest_line(line)
}

#[tauri::command]
pub fn digest_line() -> Option<String> {
    last_digest(&paths::data_root())
}

fn spawn_detached(cmd: &mut Command) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW：不要在用户面前弹控制台
        cmd.creation_flags(0x0800_0000);
    }
    cmd.spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn start_metabolize() -> Result<(), String> {
    let root = paths::data_root();
    let script = root.join("metabolize.ps1");
    if !script.is_file() {
        return Err(format!("找不到 {}", script.display()));
    }
    conversation::log("代谢", "启动 metabolize.ps1");
    let mut cmd = Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
        .arg(&script)
        .current_dir(&root);
    spawn_detached(&mut cmd)
}

fn archive_dir() -> Result<PathBuf, String> {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or("USERPROFILE 未设置")?;
    let archive = home.join("Downloads").join("_归档");
    let fallback = home.join("Downloads");
    Ok(if archive.is_dir() { archive } else { fallback })
}

#[tauri::command]
pub fn open_archive() -> Result<(), String> {
    let target = archive_dir()?;
    Command::new("explorer.exe")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn open_folder(path: String) -> Result<String, String> {
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or("USERPROFILE 未设置")?;
    let cleaned = path.trim().trim_matches('"').to_string();
    let key = cleaned.to_lowercase();
    let resolved = match key.as_str() {
        "c:" | "c:\\" | "c:/" => PathBuf::from("C:/"),
        "downloads" | "下载" => home.join("Downloads"),
        "desktop" | "桌面" => home.join("Desktop"),
        "documents" | "文档" => home.join("Documents"),
        "pictures" | "图片" => home.join("Pictures"),
        "videos" | "视频" => home.join("Videos"),
        _ => PathBuf::from(&cleaned),
    };
    if !resolved.is_dir() {
        return Err(format!("文件夹不存在：{}", resolved.display()));
    }
    win32::shell_open(&resolved.to_string_lossy(), "", "")?;
    Ok(format!("已打开 {}", resolved.display()))
}

#[tauri::command]
pub fn open_log() -> Result<(), String> {
    let log = paths::data_root().join("logs").join("metabolize.log");
    if !log.is_file() {
        return Err("代谢日志还不存在".into());
    }
    Command::new("notepad.exe")
        .arg(log)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// 把 `shortcuts-backup/<User|Public>` 里的条目移回对应桌面，返回恢复数量。
pub fn restore_shortcuts_from(backup: &Path, target: &Path) -> u32 {
    let Ok(entries) = std::fs::read_dir(backup) else {
        return 0;
    };
    let mut restored = 0;
    for entry in entries.flatten() {
        let source = entry.path();
        let destination = target.join(entry.file_name());
        if destination.exists() {
            let _ = if destination.is_dir() {
                std::fs::remove_dir_all(&destination)
            } else {
                std::fs::remove_file(&destination)
            };
        }
        if std::fs::rename(&source, &destination).is_ok() {
            restored += 1;
        }
    }
    restored
}

#[tauri::command]
pub fn restore_shortcuts() -> Result<u32, String> {
    let root = paths::data_root();
    let backup = root.join("shortcuts-backup");
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .ok_or("USERPROFILE 未设置")?;
    let public = std::env::var_os("PUBLIC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"));

    let mut restored = 0;
    restored += restore_shortcuts_from(&backup.join("User"), &home.join("Desktop"));
    restored += restore_shortcuts_from(&backup.join("Public"), &public.join("Desktop"));
    win32::sh_change_notify();
    Ok(restored)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char);
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// 快速搜索：直接用默认浏览器打开 Bing，不经过 Claude。
#[tauri::command]
pub fn web_search(query: String) -> Result<String, String> {
    let keyword = query.trim();
    if keyword.is_empty() {
        return Err("搜索内容为空".to_string());
    }
    let url = format!(
        "https://www.bing.com/search?q={}",
        percent_encode(keyword)
    );
    conversation::log("搜索", &format!("Bing：{keyword}"));
    win32::shell_open(&url, "", "")?;
    Ok(format!("已在 Bing 搜索：{keyword}"))
}

/// 快速查询内存占用前 5 的进程；只读，不需要确认。
#[tauri::command]
pub fn top_memory_processes() -> Result<String, String> {
    conversation::log("查询", "内存占用 Top5");
    let script = "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; Get-Process | Where-Object { $_.ProcessName -notin @('Memory Compression','vmmem','System','Registry','Idle') } | Group-Object ProcessName | ForEach-Object { [pscustomobject]@{ Name=$_.Name; Count=$_.Count; MB=[math]::Round((($_.Group | Measure-Object WorkingSet64 -Sum).Sum)/1MB,0) } } | Sort-Object MB -Descending | Select-Object -First 5 | ForEach-Object { '{0} · {1:N0} MB · {2} 个进程' -f $_.Name, $_.MB, $_.Count }";
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ])
    .stdin(std::process::Stdio::null())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let output = cmd.output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let result = if text.is_empty() {
        "没有读到进程信息".to_string()
    } else {
        text
    };
    conversation::log("结果", &result);
    Ok(result)
}

/// 旧版「打开 Antigravity / 找奕舒」：把状态消息写入剪贴板并切到 Antigravity。
#[tauri::command]
pub fn yishu_bridge() -> Result<bool, String> {
    let telemetry = crate::telemetry::sample();
    let message = format!(
        "奕舒，看看电脑现在状态：CPU {}%、内存 {}%、C盘剩余 {:.1}G。",
        telemetry.cpu, telemetry.ram, telemetry.c_free
    );
    if !win32::copy_to_clipboard(&message) {
        return Err("复制到剪贴板失败".into());
    }
    Ok(win32::focus_antigravity())
}

#[cfg(test)]
mod tests {
    use super::{parse_digest_line, restore_shortcuts_from};

    #[test]
    fn parses_mb_line() {
        let line = "2026-12-02 08:44:12 | temp=1.0MB | pkg=0.0MB | archived=0 files (0MB)";
        assert_eq!(
            parse_digest_line(line).as_deref(),
            Some("最近吐纳(12-02 08:44)：释放 1 MB · 归档 0 项")
        );
    }

    #[test]
    fn parses_gb_line() {
        let line = "2026-12-02 08:44:12 | temp=1024MB | pkg=0.5MB | archived=12 files (8MB)";
        assert_eq!(
            parse_digest_line(line).as_deref(),
            Some("最近吐纳(12-02 08:44)：释放 1.00 GB · 归档 12 项")
        );
    }

    #[test]
    fn rejects_unrelated_line() {
        assert_eq!(parse_digest_line("starting metabolize..."), None);
    }

    #[test]
    fn percent_encodes_search_keywords() {
        assert_eq!(
            super::percent_encode("巴菲特"),
            "%E5%B7%B4%E8%8F%B2%E7%89%B9"
        );
        assert_eq!(super::percent_encode("rust lang"), "rust+lang");
        assert_eq!(super::percent_encode("a-b_c.d~e"), "a-b_c.d~e");
    }

    #[test]
    fn moves_backup_entries_to_target() {
        let base = std::env::temp_dir().join(format!(
            "yishu-restore-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let backup = base.join("backup");
        let target = base.join("target");
        std::fs::create_dir_all(&backup).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(backup.join("demo.lnk"), b"x").unwrap();

        let count = restore_shortcuts_from(&backup, &target);
        assert_eq!(count, 1);
        assert!(target.join("demo.lnk").is_file());
        assert!(!backup.join("demo.lnk").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}

//! 对话/执行记录：本地 `logs/chat.log`，UTF-8，超过 5MB 自动轮转。
//! 只记录本机活动，不上传；`logs/` 已在 gitignore 中。

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::process::Command;

use crate::{paths, win32};

const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

fn log_path() -> Option<std::path::PathBuf> {
    let dir = paths::data_root().join("logs");
    fs::create_dir_all(&dir).ok()?;
    Some(dir.join("chat.log"))
}

pub fn log(role: &str, text: &str) {
    let Some(path) = log_path() else {
        return;
    };
    if fs::metadata(&path)
        .map(|m| m.len() > MAX_LOG_BYTES)
        .unwrap_or(false)
    {
        let rotated = path.with_file_name(format!(
            "chat-{}.log",
            win32::local_timestamp().replace([' ', ':'], "-")
        ));
        let _ = fs::rename(&path, rotated);
    }

    let is_new = !path.exists();
    let cleaned = text.replace(['\r', '\n'], " ");
    let truncated: String = cleaned.chars().take(4000).collect();
    let mut line = String::new();
    if is_new {
        line.push('\u{FEFF}');
    }
    line.push_str(&format!(
        "{} | {} | {}\n",
        win32::local_timestamp(),
        role,
        truncated
    ));
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[tauri::command]
pub fn open_chat_log() -> Result<(), String> {
    let Some(path) = log_path() else {
        return Err("无法创建日志目录".to_string());
    };
    if !path.is_file() {
        return Err("还没有对话记录".to_string());
    }
    Command::new("notepad.exe")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

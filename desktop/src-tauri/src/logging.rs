//! 运行日志：写入数据根 `logs/desktop.log`，不可写时回退临时目录。
//! 行格式与 spike 一致：`[unix秒][pid N] msg`，便于验证脚本按 PID 过滤。

use std::io::Write as _;
use std::sync::OnceLock;

static LOG_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();

fn log_path() -> &'static std::path::PathBuf {
    LOG_PATH.get_or_init(|| {
        let dir = crate::paths::data_root().join("logs");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("desktop.log");
        match std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            Ok(_) => path,
            Err(_) => std::env::temp_dir().join("yishu-pulse-desktop.log"),
        }
    })
}

pub fn log(msg: &str) {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path())
    {
        let _ = writeln!(f, "[{stamp}][pid {}] {msg}", std::process::id());
    }
}

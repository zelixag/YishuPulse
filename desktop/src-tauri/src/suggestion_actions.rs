//! 「全部建议」里的固定授权操作。
//!
//! 安全边界：
//! - 只接受白名单 operation，命令由后端固定模板生成，模型/前端不能传任意脚本；
//! - 需要管理员的操作用一次 UAC 提权（Start-Process -Verb RunAs），逐项确认；
//! - 回收站不需要提权，直接以当前用户执行；
//! - pagefile 等依赖内存/提交量或需要重启的项不在这里自动化，仍只给步骤。
//! 设计见 docs/c-drive-migration.md。

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OperationSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub script: &'static str,
    pub elevated: bool,
    pub timeout_secs: u64,
}

pub(crate) fn operation(id: &str) -> Option<OperationSpec> {
    const OPERATIONS: &[OperationSpec] = &[
        OperationSpec {
            id: "disable_hibernation",
            label: "关闭休眠",
            script: "powercfg.exe /h off\nif ($LASTEXITCODE -ne 0) { throw \"powercfg 退出码 $LASTEXITCODE\" }",
            elevated: true,
            timeout_secs: 120,
        },
        OperationSpec {
            id: "cleanup_winsxs",
            label: "清理 WinSxS 旧组件",
            script: "DISM.exe /Online /Cleanup-Image /StartComponentCleanup\nif ($LASTEXITCODE -ne 0 -and $LASTEXITCODE -ne 3010) { throw \"DISM 退出码 $LASTEXITCODE\" }",
            elevated: true,
            timeout_secs: 900,
        },
        OperationSpec {
            id: "clear_recycle_bin",
            label: "清空回收站",
            script: "Clear-RecycleBin -Force -ErrorAction Stop",
            elevated: false,
            timeout_secs: 180,
        },
        OperationSpec {
            id: "shrink_shadow_storage",
            label: "限制系统还原点占用",
            script: "vssadmin.exe resize shadowstorage /for=C: /on=C: /maxsize=5%\nif ($LASTEXITCODE -ne 0) { throw \"vssadmin 退出码 $LASTEXITCODE\" }",
            elevated: true,
            timeout_secs: 180,
        },
    ];
    OPERATIONS.iter().find(|item| item.id == id).copied()
}

fn now_stamp() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!(
        "yishu-suggestion-{}-{}",
        std::process::id(),
        now_stamp()
    ))
}

fn ps_quote(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\'', "''")
}

fn build_script(spec: &OperationSpec, result_path: &std::path::Path) -> String {
    let result = ps_quote(result_path);
    format!(
        "$ErrorActionPreference = 'Stop'\r\n\
         try {{\r\n\
         {}\r\n\
         'OK' | Set-Content -LiteralPath '{}' -Encoding UTF8\r\n\
         }} catch {{\r\n\
         ('ERR: ' + $_.Exception.Message) | Set-Content -LiteralPath '{}' -Encoding UTF8\r\n\
         }}\r\n",
        spec.script, result, result
    )
}

fn interpret_result(spec: &OperationSpec, raw: &str) -> Result<String, String> {
    let text = raw.trim_start_matches('\u{feff}').trim();
    if text.starts_with("OK") {
        Ok(format!("{}完成。", spec.label))
    } else if let Some(error) = text.strip_prefix("ERR: ") {
        Err(format!("{}失败：{error}", spec.label))
    } else {
        Err(format!(
            "{}未返回结果（可能取消了授权，或系统拒绝了操作）。",
            spec.label
        ))
    }
}

pub(crate) fn run(id: &str) -> Result<String, String> {
    let spec = operation(id).ok_or("不支持的操作")?;
    let dir = temp_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("创建临时目录失败：{e}"))?;
    let script_path = dir.join("run.ps1");
    let result_path = dir.join("result.txt");
    fs::write(&script_path, build_script(&spec, &result_path))
        .map_err(|e| format!("写入临时脚本失败：{e}"))?;

    crate::logging::log(&format!(
        "suggestion: 开始 {}（elevated={}）",
        spec.id, spec.elevated
    ));

    let mut command = Command::new("powershell.exe");
    command.args(["-NoProfile", "-ExecutionPolicy", "Bypass"]);
    if spec.elevated {
        let launcher = format!(
            "Start-Process -FilePath 'powershell.exe' -Verb RunAs -Wait -WindowStyle Hidden \
             -ArgumentList @('-NoProfile','-ExecutionPolicy','Bypass','-File','{}')",
            ps_quote(&script_path)
        );
        command.args(["-Command", launcher.as_str()]);
    } else {
        command
            .arg("-File")
            .arg(&script_path);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);

    let mut child = command.spawn().map_err(|e| format!("启动 PowerShell 失败：{e}"))?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(spec.timeout_secs) {
                    let _ = child.kill();
                    let _ = fs::remove_dir_all(&dir);
                    return Err(format!(
                        "{}超时（{} 秒），可能仍在后台执行，请稍后手动检查。",
                        spec.label, spec.timeout_secs
                    ));
                }
                thread::sleep(Duration::from_millis(200));
            }
            Err(error) => {
                let _ = fs::remove_dir_all(&dir);
                return Err(format!("等待操作完成失败：{error}"));
            }
        }
    };

    let raw = fs::read_to_string(&result_path).unwrap_or_default();
    let _ = fs::remove_dir_all(&dir);
    let result = interpret_result(&spec, &raw);
    match &result {
        Ok(message) => crate::logging::log(&format!("suggestion: {message}")),
        Err(error) => crate::logging::log(&format!(
            "suggestion: {}（exit={:?}）",
            error,
            status.code()
        )),
    }
    result
}

#[tauri::command]
pub async fn run_migration_suggestion(operation: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || run(&operation))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_operations_use_fixed_scripts() {
        let winsxs = operation("cleanup_winsxs").expect("缺少 winsxs");
        assert!(winsxs.script.contains("DISM.exe"));
        assert!(winsxs.elevated);

        let recycle = operation("clear_recycle_bin").expect("缺少回收站");
        assert!(!recycle.elevated);

        assert!(operation("unknown").is_none());
        assert!(operation("diskpart").is_none());
    }

    #[test]
    fn interprets_ok_error_and_missing_result() {
        let spec = operation("cleanup_winsxs").unwrap();
        assert_eq!(
            interpret_result(&spec, "\u{feff}OK\r\n").unwrap(),
            "清理 WinSxS 旧组件完成。"
        );
        assert_eq!(
            interpret_result(&spec, "ERR: 拒绝访问").unwrap_err(),
            "清理 WinSxS 旧组件失败：拒绝访问"
        );
        assert!(interpret_result(&spec, "").is_err());
    }

    #[test]
    fn script_writes_ok_or_error_to_result_file() {
        let spec = operation("disable_hibernation").unwrap();
        let script = build_script(&spec, std::path::Path::new("C:/temp/result.txt"));
        assert!(script.contains("powercfg.exe /h off"));
        assert!(script.contains("Set-Content -LiteralPath 'C:/temp/result.txt'"));
        assert!(script.contains("'OK'"));
    }
}

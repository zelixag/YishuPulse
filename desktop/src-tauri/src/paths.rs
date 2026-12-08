//! 数据根解析：与旧 PowerShell 主程序共用同一份运行时数据。
//!
//! 查找顺序：`YISHU_ROOT` 环境变量 → 从 exe 向上找含 `YishuPulse.ps1` 的目录
//! → `%USERPROFILE%\YishuPulse`。

use std::path::{Path, PathBuf};

pub fn data_root() -> PathBuf {
    if let Some(root) = std::env::var_os("YISHU_ROOT").map(PathBuf::from) {
        if root.is_dir() {
            return root;
        }
    }
    let exe = std::env::current_exe().ok();
    let home = std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_default();
    resolve_root(exe.as_deref(), &home)
}

fn resolve_root(exe: Option<&Path>, home: &Path) -> PathBuf {
    if let Some(exe) = exe {
        // ancestors() 首项是 exe 文件本身，从父目录开始找
        for ancestor in exe.ancestors().skip(1) {
            if ancestor.join("YishuPulse.ps1").is_file() {
                return ancestor.to_path_buf();
            }
        }
    }
    home.join("YishuPulse")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("yishu-root-test-{tag}-{}", std::process::id()))
    }

    #[test]
    fn finds_repo_root_above_exe() {
        let root = temp_dir("above");
        let _ = fs::remove_dir_all(&root);
        let exe_dir = root.join("desktop/src-tauri/target/debug");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(root.join("YishuPulse.ps1"), "").unwrap();

        let exe = exe_dir.join("yishu-pulse-desktop.exe");
        assert_eq!(resolve_root(Some(&exe), Path::new("C:/Users/someone")), root);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn falls_back_to_home_when_no_marker() {
        let root = temp_dir("fallback");
        let _ = fs::remove_dir_all(&root);
        let exe_dir = root.join("elsewhere");
        fs::create_dir_all(&exe_dir).unwrap();
        let exe = exe_dir.join("app.exe");
        let home = Path::new("C:/Users/someone");

        assert_eq!(resolve_root(Some(&exe), home), home.join("YishuPulse"));
        let _ = fs::remove_dir_all(&root);
    }
}

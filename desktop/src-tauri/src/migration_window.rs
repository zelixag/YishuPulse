//! 独立的「搬到 D 盘」弹窗：展示候选、执行搬运/撤销。

use tauri::{AppHandle, Manager};

#[tauri::command]
pub fn show_migration_window(app: AppHandle) -> Result<(), String> {
    let win = app
        .get_webview_window("migrate")
        .ok_or("搬家窗口不存在")?;
    let _ = win.show();
    let _ = win.unminimize();
    let _ = win.center();
    let _ = win.set_focus();
    let _ = win.eval("window.__yishuLoadMigration && window.__yishuLoadMigration()");
    Ok(())
}

//! 独立的 C 盘清理弹窗：卡片把 AI 清单交给这里，弹窗负责展示/勾选/执行。

use std::sync::{Mutex, OnceLock};

use tauri::{AppHandle, Manager};

use crate::steward::CleanupPlan;

static CLEANUP_PLAN: OnceLock<Mutex<Option<CleanupPlan>>> = OnceLock::new();

fn state() -> &'static Mutex<Option<CleanupPlan>> {
    CLEANUP_PLAN.get_or_init(|| Mutex::new(None))
}

#[tauri::command]
pub fn show_cleanup_window(app: AppHandle, plan: CleanupPlan) -> Result<(), String> {
    *state().lock().map_err(|e| e.to_string())? = Some(plan);
    let win = app
        .get_webview_window("cleanup")
        .ok_or("清理窗口不存在")?;
    let _ = win.center();
    let _ = win.show();
    let _ = win.set_focus();
    let _ = win.eval("window.__yishuLoadCleanupPlan && window.__yishuLoadCleanupPlan()");
    Ok(())
}

#[tauri::command]
pub fn get_cleanup_plan() -> Option<CleanupPlan> {
    state().lock().ok().and_then(|guard| guard.clone())
}

/// 任务开始时提前打开清理窗口：清掉旧清单，初始化进度并启动 AI 解说。
#[tauri::command]
pub fn show_cleanup_progress(app: AppHandle, question: String) -> Result<(), String> {
    *state().lock().map_err(|e| e.to_string())? = None;
    crate::progress::cleanup_begin(&question);
    let win = app
        .get_webview_window("cleanup")
        .ok_or("清理窗口不存在")?;
    let _ = win.center();
    let _ = win.show();
    let _ = win.set_focus();
    let _ = win.eval("window.__yishuLoadCleanupPlan && window.__yishuLoadCleanupPlan()");
    Ok(())
}

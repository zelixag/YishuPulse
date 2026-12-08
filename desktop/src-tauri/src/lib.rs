// YishuPulse desktop (Tauri) — M1 系统壳：
// 1) 壁纸窗口 SetParent 进 WorkerW（桌面图标下层）
// 2) 全局热键切换卡片窗口（开发期 Alt+Shift+Y，切换后接管 Alt+Y）
// 3) 托盘 + 单实例 + 退出还原桌面壁纸
// 4) 异步调用本机 claude.exe（stdin UTF-8）
//
// 迁移规格见 docs/tauri-migration.md；spike 验证档案见 spike/tauri-workerw/SPEC.md

mod agent;
mod claude;
mod cleanup_window;
mod conversation;
mod disk_map;
mod engine;
mod file_watch;
mod health;
mod logging;
mod migration;
mod migration_window;
mod narrate;
mod organizer;
mod paths;
mod progress;
mod router;
mod semantic;
mod stale;
mod state;
mod steward;
mod suggestion_actions;
mod system;
mod telemetry;
mod win32;

use std::sync::atomic::Ordering;
use std::sync::{Once, OnceLock};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use logging::log;

/// 启动时记录的原桌面壁纸路径，退出时还原。
static ORIG_WALLPAPER: OnceLock<Option<String>> = OnceLock::new();
static RESTORE_ONCE: Once = Once::new();
fn restore_desktop_once() {
    RESTORE_ONCE.call_once(|| {
        if let Some(Some(path)) = ORIG_WALLPAPER.get() {
            win32::restore_wallpaper(path);
            log(&format!("exit: 已还原桌面壁纸 {path}"));
        } else {
            log("exit: 无原壁纸记录，跳过还原");
        }
        // 任务栏被藏起来时必须恢复，否则用户找不到开始菜单和托盘
        win32::set_taskbar_visible(true);
        state::TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
        log("exit: 已恢复任务栏");
    });
}

/// 安装版首次启动：把随包脚本释放到数据根。
/// 只补缺失文件，绝不覆盖用户已有脚本；开发目录下本来就有，直接跳过。
fn seed_runtime_files(app: &AppHandle) {
    let Ok(resource_dir) = app.path().resource_dir() else {
        log("seed: 取资源目录失败，跳过");
        return;
    };
    let runtime = resource_dir.join("runtime");
    let root = paths::data_root();
    for name in ["metabolize.ps1", "ui-bridge.ps1"] {
        let src = runtime.join(name);
        let dst = root.join(name);
        if !src.is_file() || dst.exists() {
            continue;
        }
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::copy(&src, &dst) {
            Ok(_) => log(&format!("seed: 已释放 {name} -> {dst:?}")),
            Err(e) => log(&format!("seed: 复制 {name} 失败: {e}")),
        }
    }
}

#[cfg(windows)]
fn attach_wallpaper_window(app: &AppHandle) {
    use win32::Hwnd;

    let Some(win) = app.get_webview_window("wallpaper") else {
        log("attach: wallpaper 窗口不存在");
        return;
    };
    let hwnd = match win.hwnd() {
        Ok(h) => h.0 as Hwnd,
        Err(e) => {
            log(&format!("attach: 取 hwnd 失败: {e}"));
            return;
        }
    };

    // Progman 消息发出后 WorkerW 可能稍晚才就绪，重试 5 次
    for attempt in 1..=5 {
        match unsafe { win32::get_workerw() } {
            ww if ww.is_null() => {
                log(&format!("attach: 第 {attempt} 次未找到 WorkerW"));
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            ww => {
                let ok = unsafe { win32::attach_to_workerw(hwnd, ww) };
                log(&format!(
                    "attach: ok={ok} attempt={attempt} hwnd={hwnd:?} workerw={ww:?}"
                ));
                if ok {
                    return;
                }
            }
        }
    }
    log("attach: 最终失败");
}

// ---------- 卡片窗口 ----------

fn ensure_card(app: &AppHandle) -> Option<tauri::WebviewWindow> {
    if let Some(w) = app.get_webview_window("card") {
        return Some(w);
    }
    match WebviewWindowBuilder::new(app, "card", WebviewUrl::App("index.html".into()))
        .title("Yishu Card")
        .inner_size(376.0, 242.0)
        .decorations(false)
        .transparent(true)
        // 无边框窗口：shadow(true) 会在 Windows 上画 1px 白边，必须关掉
        .shadow(false)
        .background_color(tauri::window::Color(0, 0, 0, 0))
        // 旧版 Show-CompanionCard 每次呼出都会 Topmost=true；卡片上的「置顶」可再关掉
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .build()
    {
        Ok(w) => {
            // 去掉 Windows 给无边框窗口保留的 border/dlgframe（1px 白边 + 灰色外框）
            if let Ok(hwnd) = w.hwnd() {
                unsafe { win32::strip_window_frame(hwnd.0 as win32::Hwnd) };
            }
            // 主屏工作区右下角（物理像素），避免首次显示时从屏幕中央闪一下
            let area = win32::get_work_area();
            if let Ok(size) = w.outer_size() {
                let x = area.x + area.width - size.width as i32 - 12;
                let y = area.y + area.height - size.height as i32 - 12;
                let _ = w.set_position(tauri::PhysicalPosition::new(x, y));
            }
            log("card: 窗口已创建");
            Some(w)
        }
        Err(e) => {
            log(&format!("card: 创建失败 {e}"));
            None
        }
    }
}

fn toggle_card(app: &AppHandle) {
    if let Some(win) = ensure_card(app) {
        let visible = win.is_visible().unwrap_or(false);
        if visible {
            let _ = win.hide();
            log("card: hide");
        } else {
            // 旧版 Show-CompanionCard 的逻辑：每次呼出都强制置顶并抢焦点
            let _ = win.set_always_on_top(true);
            let _ = win.show();
            let _ = win.set_focus();
            log("card: show");
        }
    }
}

/// 文件落盘提醒：显示卡片并渲染一条提示，不切换卡片的显示/隐藏状态。
pub(crate) fn show_card_message(app: &AppHandle, path: &str, size: u64) {
    if let Some(win) = ensure_card(app) {
        let _ = win.set_always_on_top(true);
        let _ = win.show();
        let _ = win.set_focus();
        let path_json = serde_json::to_string(path).unwrap_or_else(|_| "\"\"".into());
        let _ = win.eval(&format!(
            "window.__yishuFileAlert && window.__yishuFileAlert({path_json}, {size});"
        ));
        log("card: file-watch 提示已弹出");
    }
}

// ---------- 托盘动作 ----------

fn set_wallpaper_enabled(app: &AppHandle, enabled: bool) {
    let Some(win) = app.get_webview_window("wallpaper") else {
        return;
    };
    if enabled {
        let _ = win.show();
        if let Ok(hwnd) = win.hwnd() {
            unsafe {
                let workerw = win32::get_workerw();
                if !workerw.is_null() {
                    win32::attach_to_workerw(hwnd.0 as win32::Hwnd, workerw);
                }
            }
        }
        log("tray: 桌面活体背景已开启");
    } else {
        let _ = win.hide();
        if let Some(Some(path)) = ORIG_WALLPAPER.get() {
            win32::restore_wallpaper(path);
        }
        log("tray: 桌面活体背景已关闭");
    }
}

fn toggle_taskbar() {
    let hidden = !state::TASKBAR_HIDDEN.load(Ordering::Relaxed);
    state::TASKBAR_HIDDEN.store(hidden, Ordering::Relaxed);
    let count = win32::set_taskbar_visible(!hidden);
    log(&format!("taskbar: hidden={hidden} count={count}"));
}

/// 托盘「切换灵珠 / 完整卡片」：先确保卡片可见，再让前端切模式。
fn toggle_mini(app: &AppHandle) {
    if let Some(win) = ensure_card(app) {
        let _ = win.show();
        let _ = win.set_focus();
        let win2 = win.clone();
        // 首次创建卡片时页面还没加载完，稍等一下再执行
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let _ = win2.eval("window.__yishuToggleMini && window.__yishuToggleMini()");
        });
    }
}

// ---------- 应用入口 ----------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            log("single-instance: 检测到第二实例，呼出卡片");
            toggle_card(app);
        }))
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            claude::ask_claude,
            win32::wallpaper_info,
            win32::work_area,
            telemetry::telemetry,
            system::digest_line,
            system::start_metabolize,
            system::open_archive,
            system::open_log,
            system::open_folder,
            system::restore_shortcuts,
            system::yishu_bridge,
            system::web_search,
            system::top_memory_processes,
            state::set_yishu_state,
            state::yishu_state,
            semantic::semantic_search,
            semantic::launch_semantic,
            semantic::open_web_app,
            agent::plan_computer_action,
            agent::execute_computer_action,
            agent::yishu_agent,
            agent::agent_step,
            agent::diagnose_disk,
            agent::cleanup_plan,
            router::route_intent,
            cleanup_window::show_cleanup_window,
            cleanup_window::get_cleanup_plan,
            cleanup_window::show_cleanup_progress,
            progress::get_cleanup_progress,
            progress::get_migration_progress,
            migration::migration_candidates,
            migration::migration_summary,
            migration::move_migration_candidates,
            migration::resume_migration_candidates,
            migration::complete_migration_entry,
            suggestion_actions::run_migration_suggestion,
            migration::undo_migration_move,
            migration::discard_migration_copy,
            migration_window::show_migration_window,
            organizer::plan_downloads_organize,
            organizer::apply_downloads_organize,
            organizer::undo_last_organize,
            health::health_snapshot,
            conversation::open_chat_log,
            steward::scan_disk_steward,
            steward::quarantine_disk_steward,
            steward::undo_last_quarantine,
            steward::scan_large_files,
            steward::quarantine_large_files,
            steward::list_quarantine,
            steward::empty_quarantine,
            steward::disk_snapshot,
            stale::stale_cleanup_plan,
            stale::get_stale_settings,
            stale::set_stale_days,
            disk_map::disk_map_status,
            engine::engine_status,
            engine::install_claude,
            engine::redeem_invite,
            engine::clear_engine_token
        ])
        .setup(|app| {
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::TrayIconBuilder;

            let handle = app.handle().clone();

            // 记录原壁纸，退出时还原
            let _ = ORIG_WALLPAPER.set(win32::read_current_wallpaper());
            log(&format!(
                "startup: data_root={:?} orig_wallpaper={:?}",
                paths::data_root(),
                ORIG_WALLPAPER.get()
            ));

            seed_runtime_files(&handle);

            // 全局热键 Alt+Shift+Y（卡片）/ Alt+Shift+T（任务栏开关，任务栏藏起来后的恢复入口）
            {
                use tauri_plugin_global_shortcut::{
                    Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState,
                };
                let card = Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyY);
                match app.global_shortcut().on_shortcut(card, |app, _s, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_card(app);
                    }
                }) {
                    Ok(()) => log("hotkey: Alt+Shift+Y 注册成功"),
                    Err(e) => log(&format!("hotkey: Alt+Shift+Y 注册失败 {e}")),
                }

                let taskbar =
                    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyT);
                match app.global_shortcut().on_shortcut(taskbar, |_app, _s, event| {
                    if event.state() == ShortcutState::Pressed {
                        toggle_taskbar();
                    }
                }) {
                    Ok(()) => log("hotkey: Alt+Shift+T 注册成功"),
                    Err(e) => log(&format!("hotkey: Alt+Shift+T 注册失败 {e}")),
                }
            }

            // 上次异常退出可能把任务栏藏起来了，启动时先恢复
            win32::set_taskbar_visible(true);
            state::TASKBAR_HIDDEN.store(false, Ordering::Relaxed);
            log("taskbar: 启动时确保可见");

            // 身体监控：每 10s 采样，进程 60s、临时目录 5min
            health::start_monitor();
            log("health: 监控线程已启动");

            // C 盘空间历史：启动记一次，之后每 6 小时一次，供 AI 判断近期变化
            std::thread::spawn(|| loop {
                steward::record_space_sample();
                std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
            });

            // 搬家残留清理：启动一次，之后每 6 小时重试删除 staged 目录（不碰 D 副本）
            std::thread::spawn(|| loop {
                migration::retry_pending_cleanups();
                std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
            });

            // 空闲磁盘地图：只在用户离开键盘时低优先级推进，详见 docs/idle-disk-map.md
            disk_map::start_background();

            // 文件落盘提醒：C 盘用户目录出现 ≥100MB 新文件时弹卡片提示
            file_watch::start(app.handle().clone());
            log("steward: 空间历史采样已启动");

            // 卡片改为配置窗口预创建（隐藏），热键只负责 show/hide，
            // 避免首次热键时在主线程里初始化 WebView2 把应用卡住。
            if let Some(card) = app.get_webview_window("card") {
                if let Ok(hwnd) = card.hwnd() {
                    unsafe { win32::strip_window_frame(hwnd.0 as win32::Hwnd) };
                }
                let area = win32::get_work_area();
                if let Ok(size) = card.outer_size() {
                    let x = area.x + area.width - size.width as i32 - 12;
                    let y = area.y + area.height - size.height as i32 - 12;
                    let _ = card.set_position(tauri::PhysicalPosition::new(x, y));
                }
                log("card: 已预创建（隐藏）");
            } else {
                log("card: 预创建窗口不存在，将在首次热键时动态创建");
            }

            // 清理弹窗：预创建、居中；点关闭只隐藏，保留下次扫描的状态
            if let Some(cleanup) = app.get_webview_window("cleanup") {
                let _ = cleanup.center();
                let cleanup_for_event = cleanup.clone();
                cleanup.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = cleanup_for_event.hide();
                    }
                });
                log("cleanup: 窗口已预创建（隐藏）");
            }
            if let Some(migrate) = app.get_webview_window("migrate") {
                let _ = migrate.center();
                let migrate_for_event = migrate.clone();
                migrate.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                        api.prevent_close();
                        let _ = migrate_for_event.hide();
                    }
                });
                log("migrate: 窗口已预创建（隐藏）");
            }

            // 仅开发构建：YISHU_DEV_ROUTER_TEST=1 时验证语义路由（打开C盘）。
            #[cfg(debug_assertions)]
            if std::env::var("YISHU_DEV_ROUTER_TEST").as_deref() == Ok("1") {
                if let Some(card) = app.get_webview_window("card") {
                    let query = std::env::var("YISHU_DEV_ROUTER_QUERY")
                        .unwrap_or_else(|_| "打开C盘".to_string());
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(4));
                        let escaped = query.replace('\\', "\\\\").replace('\'', "\\'");
                        let js = format!(
                            "document.getElementById('chatBox').value='{escaped}'; document.getElementById('askBtn').click();"
                        );
                        let _ = card.eval(js);
                        log(&format!("router-test: 已触发 {query}"));
                    });
                }
            }

            // 仅开发构建：YISHU_DEV_CLEANUP_TEST=1 时自动触发一次清理清单。
            #[cfg(debug_assertions)]
            if std::env::var("YISHU_DEV_CLEANUP_TEST").as_deref() == Ok("1") {
                if let Some(card) = app.get_webview_window("card") {
                    std::thread::spawn(move || {
                        std::thread::sleep(std::time::Duration::from_secs(4));
                        let _ = card.eval(
                            "document.getElementById('chatBox').value='C盘为什么满';                             document.getElementById('askBtn').click();",
                        );
                        log("cleanup-test: 已触发扫描清单");
                    });
                }
            }

            // 仅开发构建：YISHU_DEV_MIGRATION_TEST=1 时自动打开搬家窗口。
            #[cfg(debug_assertions)]
            if std::env::var("YISHU_DEV_MIGRATION_TEST").as_deref() == Ok("1") {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(4));
                    match migration_window::show_migration_window(handle) {
                        Ok(()) => log("migration-test: 已打开搬家窗口"),
                        Err(e) => log(&format!("migration-test: 打开失败 {e}")),
                    }
                });
            }

            // 托盘：完整对齐旧版 ContextMenuStrip（YishuPulse.ps1 1537-1589）
            let toggle_item = MenuItem::with_id(
                app,
                "toggle",
                "呼出 / 收起控制与启动器 (Alt+Shift+Y)",
                true,
                None::<&str>,
            )?;
            let wall_item = MenuItem::with_id(
                app,
                "wallpaper",
                "开启 / 关闭桌面活体背景",
                true,
                None::<&str>,
            )?;
            let style_item = MenuItem::with_id(
                app,
                "style",
                "切换背景风格（融入原壁纸 / 纯净深空）",
                true,
                None::<&str>,
            )?;
            let alien_item = MenuItem::with_id(
                app,
                "alien",
                "隐藏 / 显示桌面外星人",
                true,
                None::<&str>,
            )?;
            let icons_item = MenuItem::with_id(
                app,
                "icons",
                "隐藏 / 显示桌面剩余图标",
                true,
                None::<&str>,
            )?;
            let taskbar_item = MenuItem::with_id(
                app,
                "taskbar",
                "隐藏 / 显示任务栏 (Alt+Shift+T)",
                true,
                None::<&str>,
            )?;
            let shortcuts_item = MenuItem::with_id(
                app,
                "shortcuts",
                "恢复桌面应用快捷方式",
                true,
                None::<&str>,
            )?;
            let undo_organize_item = MenuItem::with_id(
                app,
                "undo-organize",
                "撤销上次整理",
                true,
                None::<&str>,
            )?;
            let chat_log_item = MenuItem::with_id(
                app,
                "chat-log",
                "打开对话记录",
                true,
                None::<&str>,
            )?;
            let mode_item = MenuItem::with_id(
                app,
                "mode",
                "切换灵珠 / 完整卡片",
                true,
                None::<&str>,
            )?;
            let sep1 = tauri::menu::PredefinedMenuItem::separator(app)?;
            let clean_item =
                MenuItem::with_id(app, "clean", "立即新陈代谢", true, None::<&str>)?;
            let bridge_item = MenuItem::with_id(
                app,
                "bridge",
                "打开 Antigravity / 找奕舒",
                true,
                None::<&str>,
            )?;
            let archive_item =
                MenuItem::with_id(app, "archive", "打开下载归档", true, None::<&str>)?;
            let migrate_item = MenuItem::with_id(
                app,
                "migrate",
                "搬到 D 盘（分析 C 盘大文件/缓存）",
                true,
                None::<&str>,
            )?;
            let sep2 = tauri::menu::PredefinedMenuItem::separator(app)?;
            let quit_item = MenuItem::with_id(
                app,
                "quit",
                "退出 YishuPulse（还原桌面背景）",
                true,
                None::<&str>,
            )?;
            let menu = Menu::with_items(
                app,
                &[
                    &toggle_item,
                    &wall_item,
                    &style_item,
                    &alien_item,
                    &icons_item,
                    &taskbar_item,
                    &shortcuts_item,
                    &undo_organize_item,
                    &chat_log_item,
                    &mode_item,
                    &sep1,
                    &clean_item,
                    &bridge_item,
                    &archive_item,
                    &migrate_item,
                    &sep2,
                    &quit_item,
                ],
            )?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .tooltip("YishuPulse · 活体吐息桌面背景")
                // 旧版：右键菜单、双击切换卡片；左键不弹菜单
                .show_menu_on_left_click(false)
                .on_tray_icon_event(|tray, event| {
                    if let tauri::tray::TrayIconEvent::DoubleClick {
                        button: tauri::tray::MouseButton::Left,
                        ..
                    } = event
                    {
                        toggle_card(tray.app_handle());
                    }
                })
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "toggle" => toggle_card(app),
                    "wallpaper" => {
                        let next = !state::WALLPAPER_ENABLED.load(Ordering::Relaxed);
                        state::WALLPAPER_ENABLED.store(next, Ordering::Relaxed);
                        set_wallpaper_enabled(app, next);
                    }
                    "style" => {
                        let next = !state::WALLPAPER_BLEND.load(Ordering::Relaxed);
                        state::WALLPAPER_BLEND.store(next, Ordering::Relaxed);
                        log(&format!("tray: 壁纸融合模式={next}"));
                    }
                    "alien" => {
                        let next = !state::ALIEN_VISIBLE.load(Ordering::Relaxed);
                        state::ALIEN_VISIBLE.store(next, Ordering::Relaxed);
                        log(&format!("tray: 桌面外星人显示={next}"));
                    }
                    "icons" => match win32::toggle_desktop_icons() {
                        Ok(hidden) => log(&format!("tray: 桌面图标隐藏={hidden}")),
                        Err(e) => log(&format!("tray: 切换桌面图标失败 {e}")),
                    },
                    "taskbar" => toggle_taskbar(),
                    "shortcuts" => match system::restore_shortcuts() {
                        Ok(count) => log(&format!("tray: 恢复快捷方式 {count} 个")),
                        Err(e) => log(&format!("tray: 恢复快捷方式失败 {e}")),
                    },
                    "undo-organize" => match organizer::undo_last_organize() {
                        Ok(message) => log(&format!("tray: {message}")),
                        Err(e) => log(&format!("tray: 撤销整理失败 {e}")),
                    },
                    "chat-log" => match conversation::open_chat_log() {
                        Ok(()) => log("tray: 打开对话记录"),
                        Err(e) => log(&format!("tray: 打开对话记录失败 {e}")),
                    },
                    "mode" => toggle_mini(app),
                    "clean" => match system::start_metabolize() {
                        Ok(()) => log("tray: 启动代谢"),
                        Err(e) => log(&format!("tray: 启动代谢失败 {e}")),
                    },
                    "bridge" => match system::yishu_bridge() {
                        Ok(focused) => log(&format!("tray: 找奕舒 focused={focused}")),
                        Err(e) => log(&format!("tray: 找奕舒失败 {e}")),
                    },
                    "archive" => match system::open_archive() {
                        Ok(()) => log("tray: 打开下载归档"),
                        Err(e) => log(&format!("tray: 打开归档失败 {e}")),
                    },
                    "migrate" => match migration_window::show_migration_window(app.clone()) {
                        Ok(()) => log("tray: 打开搬家窗口"),
                        Err(e) => log(&format!("tray: 打开搬家窗口失败 {e}")),
                    },
                    "quit" => {
                        log("tray: quit");
                        app.exit(0);
                    }
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            log("tray: 已创建（完整菜单）");

            // WorkerW 嵌入
            #[cfg(windows)]
            attach_wallpaper_window(&handle);

            // 验收钩子：YISHU_AUTO_EXIT=<秒> 时自动退出，用于验证退出还原壁纸
            if let Some(secs) = std::env::var("YISHU_AUTO_EXIT")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
            {
                let h = handle.clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(secs));
                    log("auto-exit: 触发退出");
                    h.exit(0);
                });
            }

            claude::maybe_run_selftest();

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|_app, event| {
        if let tauri::RunEvent::Exit = event {
            restore_desktop_once();
        }
    });
}

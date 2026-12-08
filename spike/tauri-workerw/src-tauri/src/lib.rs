// YishuPulse Tauri spike:
// 1) 把 Tauri 窗口 SetParent 进 WorkerW（桌面图标下层）
// 2) 全局热键 Alt+Y 切换卡片窗口
// 3) 托盘 + 单实例
// 4) 异步调用本机 claude.exe（stdin UTF-8）

use std::ffi::c_void;
use std::sync::atomic::{AtomicPtr, Ordering};

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

// ---------- 日志 ----------

fn log(msg: &str) {
    use std::io::Write as _;
    let path = std::env::temp_dir().join("yishu-tauri-spike.log");
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{stamp}][pid {}] {msg}", std::process::id());
    }
}

// ---------- WorkerW FFI ----------

#[cfg(windows)]
mod win32 {
    use super::*;

    pub type Hwnd = *mut c_void;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(lpClassName: *const u16, lpWindowName: *const u16) -> Hwnd;
        fn FindWindowExW(
            hwndParent: Hwnd,
            hwndChildAfter: Hwnd,
            lpszClass: *const u16,
            lpszWindow: *const u16,
        ) -> Hwnd;
        fn SendMessageTimeoutW(
            hwnd: Hwnd,
            msg: u32,
            wparam: usize,
            lparam: isize,
            fuFlags: u32,
            uTimeout: u32,
            lpdwResult: *mut usize,
        ) -> isize;
        fn EnumWindows(
            lpEnumFunc: Option<unsafe extern "system" fn(Hwnd, isize) -> i32>,
            lParam: isize,
        ) -> i32;
        fn SetParent(hwndChild: Hwnd, hwndNewParent: Hwnd) -> Hwnd;
        fn GetParent(hwnd: Hwnd) -> Hwnd;
        fn GetClassNameW(hwnd: Hwnd, lpClassName: *mut u16, nMaxCount: i32) -> i32;
        fn MoveWindow(hwnd: Hwnd, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
        fn SetWindowPos(
            hwnd: Hwnd,
            hwndInsertAfter: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn GetWindowRect(hwnd: Hwnd, lpRect: *mut Rect) -> i32;
        fn GetWindowLongPtrW(hwnd: Hwnd, nIndex: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: Hwnd, nIndex: i32, dwNewLong: isize) -> isize;
        fn GetSystemMetrics(nIndex: i32) -> i32;
        fn IsWindow(hwnd: Hwnd) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
    }

    #[repr(C)]
    pub struct Rect {
        pub left: i32,
        pub top: i32,
        pub right: i32,
        pub bottom: i32,
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    static WORKERW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

    unsafe extern "system" fn enum_windows_cb(hwnd: Hwnd, _lparam: isize) -> i32 {
        // 找到带 SHELLDLL_DefView 子窗口的顶层窗口，取它后面的同级 WorkerW
        let class = wide("SHELLDLL_DefView");
        let defview =
            unsafe { FindWindowExW(hwnd, std::ptr::null_mut(), class.as_ptr(), std::ptr::null()) };
        if !defview.is_null() {
            let wclass = wide("WorkerW");
            let found = unsafe {
                FindWindowExW(std::ptr::null_mut(), hwnd, wclass.as_ptr(), std::ptr::null())
            };
            if !found.is_null() {
                WORKERW.store(found, Ordering::SeqCst);
            }
        }
        1
    }

    pub unsafe fn get_workerw() -> Hwnd {
        unsafe {
            let progman_class = wide("Progman");
            let progman = FindWindowW(progman_class.as_ptr(), std::ptr::null());
            if progman.is_null() {
                log("WorkerW: Progman 未找到");
                return std::ptr::null_mut();
            }
            // 0x052C: 让 Windows 生成 WorkerW 窗口
            let mut result: usize = 0;
            SendMessageTimeoutW(progman, 0x052C, 0, 0, 0, 1000, &mut result);

            WORKERW.store(std::ptr::null_mut(), Ordering::SeqCst);
            EnumWindows(Some(enum_windows_cb), 0);
            WORKERW.load(Ordering::SeqCst)
        }
    }

    /// 照搬原 PowerShell 内嵌 C#：清 WS_POPUP、设 WS_CHILD、加
    /// WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE，SetParent 后铺满虚拟屏幕。
    pub unsafe fn attach_to_workerw(child: Hwnd, workerw: Hwnd) -> bool {
        unsafe {
            if child.is_null() || workerw.is_null() || IsWindow(workerw) == 0 {
                return false;
            }
            let style = GetWindowLongPtrW(child, -16);
            SetWindowLongPtrW(child, -16, (style & !0x8000_0000isize) | 0x4000_0000isize);
            let ex_style = GetWindowLongPtrW(child, -20);
            SetWindowLongPtrW(child, -20, ex_style | 0x80 | 0x0800_0000);
            let prev_parent = SetParent(child, workerw);
            let now_parent = GetParent(child);
            let mut class_buf = [0u16; 64];
            let class_len = GetClassNameW(workerw, class_buf.as_mut_ptr(), 64);
            let parent_class = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            log(&format!(
                "attach: SetParent 原父={prev_parent:?} 现父={now_parent:?} 目标={workerw:?} 目标类={parent_class}"
            ));
            let w = GetSystemMetrics(78); // SM_CXVIRTUALSCREEN
            let h = GetSystemMetrics(79); // SM_CYVIRTUALSCREEN
            MoveWindow(child, 0, 0, w, h, 1);
            // 置顶到 WorkerW 子窗口 z-order 顶部（不影响该父窗口之外的桌面图标层）
            SetWindowPos(
                child,
                std::ptr::null_mut(), // HWND_TOP
                0,
                0,
                0,
                0,
                0x0001 | 0x0002 | 0x0010 | 0x0040, // NOSIZE|NOMOVE|NOACTIVATE|SHOWWINDOW
            );
            let mut rect = Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            GetWindowRect(child, &mut rect);
            log(&format!(
                "attach: visible={} rect=({},{})-({}, {}) z后父={:?}",
                IsWindowVisible(child),
                rect.left,
                rect.top,
                rect.right,
                rect.bottom,
                GetParent(child)
            ));
            now_parent == workerw
        }
    }
}

#[cfg(windows)]
fn attach_wallpaper_window(app: &AppHandle) {
    use win32::*;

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
        match unsafe { get_workerw() } {
            ww if ww.is_null() => {
                log(&format!("attach: 第 {attempt} 次未找到 WorkerW"));
                std::thread::sleep(std::time::Duration::from_millis(300));
            }
            ww => {
                let ok = unsafe { attach_to_workerw(hwnd, ww) };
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
        .inner_size(380.0, 320.0)
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .resizable(false)
        .visible(false)
        .center()
        .build()
    {
        Ok(w) => {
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
            let _ = win.show();
            let _ = win.set_focus();
            log("card: show");
        }
    }
}

// ---------- Claude CLI ----------

fn run_claude(prompt: &str) -> Result<String, String> {
    use std::io::Read as _;
    use std::io::Write as _;

    let appdata = std::env::var("APPDATA").map_err(|e| e.to_string())?;
    let exe = format!(
        r"{appdata}\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe"
    );
    if !std::path::Path::new(&exe).exists() {
        return Err(format!("claude.exe 不存在: {exe}"));
    }

    let session = std::env::temp_dir().join("yishu-tauri-spike-session");
    std::fs::create_dir_all(&session).map_err(|e| e.to_string())?;

    let mut cmd = std::process::Command::new(&exe);
    cmd.args(["-c", "-p", "--output-format", "text"])
        .current_dir(&session)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = cmd.spawn().map_err(|e| format!("spawn 失败: {e}"))?;
    let mut stdin = child.stdin.take().ok_or("拿不到 stdin")?;
    let input = prompt.as_bytes().to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
        // stdin 在此 drop，向 claude 发 EOF
    });
    let stdout = child.stdout.take().ok_or("拿不到 stdout")?;
    let stderr = child.stderr.take().ok_or("拿不到 stderr")?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let mut r = std::io::BufReader::new(stdout);
        let _ = r.read_to_string(&mut s);
        s
    });
    let err_reader = std::thread::spawn(move || {
        let mut s = String::new();
        let mut r = std::io::BufReader::new(stderr);
        let _ = r.read_to_string(&mut s);
        s
    });

    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed().as_secs() > 150 {
                    let _ = child.kill();
                    return Err("claude 调用超时（150s）".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    }

    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    if out.trim().is_empty() {
        return Err(format!("claude 无输出（stderr: {}）", err.trim()));
    }
    Ok(out.trim().to_string())
}

#[tauri::command]
async fn ask_claude(prompt: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || run_claude(&prompt))
        .await
        .map_err(|e| e.to_string())?
}

/// 环境变量 SPIKE_TEST_CLAUDE=1 时，启动自动跑一次 claude 调用并写日志（验证 D1）
fn maybe_run_claude_selftest() {
    if std::env::var("SPIKE_TEST_CLAUDE").as_deref() == Ok("1") {
        std::thread::spawn(|| {
            log("claude-selftest: 开始");
            let result = run_claude("请用一个词回答：你好");
            log(&format!("claude-selftest: {result:?}"));
        });
    }
}

// ---------- 应用入口 ----------

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            log("single-instance: 检测到第二实例，呼出卡片");
            toggle_card(app);
        }))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, _shortcut, event| {
                    if event.state() == tauri_plugin_global_shortcut::ShortcutState::Pressed {
                        toggle_card(app);
                    }
                })
                .build(),
        )
        .invoke_handler(tauri::generate_handler![ask_claude])
        .setup(|app| {
            use tauri::menu::{Menu, MenuItem};
            use tauri::tray::TrayIconBuilder;

            let handle = app.handle().clone();

            // 全局热键 Alt+Shift+Y
            // 注：主程序 YishuPulse 运行时占用 Alt+Y，spike 共存期间避开它
            {
                use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};
                let shortcut =
                    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyY);
                match app.global_shortcut().register(shortcut) {
                    Ok(()) => log("hotkey: Alt+Shift+Y 注册成功"),
                    Err(e) => log(&format!("hotkey: 注册失败 {e}")),
                }
            }

            // 托盘
            let toggle_item = MenuItem::with_id(
                app,
                "toggle",
                "显示卡片 (Alt+Y)",
                true,
                None::<&str>,
            )?;
            let quit_item = MenuItem::with_id(app, "quit", "退出 YishuPulse Spike", true, None::<&str>)?;
            let menu = Menu::with_items(app, &[&toggle_item, &quit_item])?;
            let mut tray = TrayIconBuilder::new()
                .menu(&menu)
                .show_menu_on_left_click(true)
                .on_menu_event(|app, event| match event.id.as_ref() {
                    "quit" => {
                        log("tray: quit");
                        app.exit(0);
                    }
                    "toggle" => toggle_card(app),
                    _ => {}
                });
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.build(app)?;
            log("tray: 已创建");

            // WorkerW 嵌入
            #[cfg(windows)]
            attach_wallpaper_window(&handle);

            maybe_run_claude_selftest();

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

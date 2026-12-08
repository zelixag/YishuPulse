//! Win32 FFI：WorkerW 壁纸嵌入、窗口查询、原壁纸读取/还原。
//! 逻辑照搬旧 PowerShell 内嵌 C# 与 spike 的已验证实现。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering};

use crate::logging::log;

pub type Hwnd = *mut c_void;

#[repr(C)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

const HKEY_CURRENT_USER: isize = 0x8000_0001u32 as isize;
const SPI_SETDESKWALLPAPER: u32 = 0x0014;
const SPI_GETWORKAREA: u32 = 0x0030;
const SPIF_UPDATEINIFILE: u32 = 0x0001;
const SPIF_SENDCHANGE: u32 = 0x0002;
const RRF_RT_REG_SZ: u32 = 0x0002;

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
    fn SystemParametersInfoW(
        uiAction: u32,
        uiParam: u32,
        pvParam: *mut c_void,
        fWinIni: u32,
    ) -> i32;
    fn GetWindowTextW(hwnd: Hwnd, lpString: *mut u16, nMaxCount: i32) -> i32;
    fn IsIconic(hwnd: Hwnd) -> i32;
    fn ShowWindow(hwnd: Hwnd, nCmdShow: i32) -> i32;
    fn SetForegroundWindow(hwnd: Hwnd) -> i32;
    fn OpenClipboard(hwndNewOwner: Hwnd) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(uFormat: u32, hMem: Hwnd) -> Hwnd;
    fn CloseClipboard() -> i32;
    fn GetLastInputInfo(plii: *mut LastInputInfo) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, bytes: usize) -> Hwnd;
    fn GlobalLock(mem: Hwnd) -> *mut c_void;
    fn GlobalUnlock(mem: Hwnd) -> i32;
    fn GetLocalTime(system_time: *mut LocalSystemTime);
    fn GetTickCount() -> u32;
    fn GetCurrentThread() -> Hwnd;
    fn SetThreadPriority(handle: Hwnd, priority: i32) -> i32;
}

#[repr(C)]
struct LastInputInfo {
    cb_size: u32,
    tick: u32,
}

/// 距最后一次键盘/鼠标输入的秒数。用于只在用户空闲时跑磁盘地图。
pub fn idle_seconds() -> u32 {
    let mut info = LastInputInfo {
        cb_size: std::mem::size_of::<LastInputInfo>() as u32,
        tick: 0,
    };
    let ok = unsafe { GetLastInputInfo(&mut info) };
    if ok == 0 {
        return 0;
    }
    let now = unsafe { GetTickCount() };
    now.wrapping_sub(info.tick) / 1000
}

/// 把当前线程降到最低优先级，避免后台扫描抢前台。
pub fn set_current_thread_idle() {
    const THREAD_PRIORITY_IDLE: i32 = -15;
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_IDLE);
    }
}

#[repr(C)]
struct LocalSystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

pub fn local_timestamp() -> String {
    let mut now = LocalSystemTime {
        year: 0,
        month: 0,
        day_of_week: 0,
        day: 0,
        hour: 0,
        minute: 0,
        second: 0,
        milliseconds: 0,
    };
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        now.year, now.month, now.day, now.hour, now.minute, now.second
    )
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHChangeNotify(
        event_id: i32,
        flags: u32,
        item1: *const c_void,
        item2: *const c_void,
    );
    fn ShellExecuteW(
        hwnd: Hwnd,
        operation: *const u16,
        file: *const u16,
        parameters: *const u16,
        directory: *const u16,
        show_cmd: i32,
    ) -> isize;
}

/// 用 ShellExecuteW 打开应用/协议/快捷方式，等价于旧版 Start-Process。
pub fn shell_open(file: &str, parameters: &str, work_dir: &str) -> Result<(), String> {
    let operation = wide("open");
    let file_wide = wide(file);
    let params_wide = if parameters.trim().is_empty() {
        Vec::new()
    } else {
        wide(parameters)
    };
    let dir_wide = if work_dir.trim().is_empty() {
        Vec::new()
    } else {
        wide(work_dir)
    };
    let rc = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file_wide.as_ptr(),
            if params_wide.is_empty() {
                std::ptr::null()
            } else {
                params_wide.as_ptr()
            },
            if dir_wide.is_empty() {
                std::ptr::null()
            } else {
                dir_wide.as_ptr()
            },
            1, // SW_SHOWNORMAL
        )
    };
    if rc > 32 {
        Ok(())
    } else {
        Err(format!("ShellExecute 失败 rc={rc}"))
    }
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        hkey: isize,
        lpSubKey: *const u16,
        lpValue: *const u16,
        dwFlags: u32,
        pdwType: *mut u32,
        pvData: *mut c_void,
        pcbData: *mut u32,
    ) -> i32;
    fn RegOpenKeyExW(
        hkey: isize,
        lpSubKey: *const u16,
        ulOptions: u32,
        samDesired: u32,
        phkResult: *mut isize,
    ) -> i32;
    fn RegSetValueExW(
        hkey: isize,
        lpValueName: *const u16,
        reserved: u32,
        dwType: u32,
        lpData: *const u8,
        cbData: u32,
    ) -> i32;
    fn RegCloseKey(hkey: isize) -> i32;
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
        let found =
            unsafe { FindWindowExW(std::ptr::null_mut(), hwnd, wclass.as_ptr(), std::ptr::null()) };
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

/// 清 WS_POPUP、设 WS_CHILD、加 WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE，
/// SetParent 后铺满虚拟屏幕，并置顶到 WorkerW 子窗口 z-order 顶部。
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

/// 读取 HKCU\Control Panel\Desktop 的 WallPaper 值（当前桌面壁纸路径）。
const WS_BORDER: isize = 0x0080_0000;
const WS_DLGFRAME: isize = 0x0040_0000;
const WS_SYSMENU: isize = 0x0008_0000;
const WS_MINIMIZEBOX: isize = 0x0002_0000;
const WS_MAXIMIZEBOX: isize = 0x0001_0000;
const WS_EX_WINDOWEDGE: isize = 0x0000_0100;

/// Tauri 的无边框窗口仍带 WS_BORDER / WS_DLGFRAME / WS_EX_WINDOWEDGE，
/// 会在透明卡片周围画出 1px 白边和灰色外框。创建后显式清掉。
pub unsafe fn strip_window_frame(hwnd: Hwnd) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, -16);
        SetWindowLongPtrW(
            hwnd,
            -16,
            style & !(WS_BORDER | WS_DLGFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX),
        );
        let ex_style = GetWindowLongPtrW(hwnd, -20);
        SetWindowLongPtrW(hwnd, -20, ex_style & !WS_EX_WINDOWEDGE);
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            0x0001 | 0x0002 | 0x0004 | 0x0010 | 0x0020, // NOSIZE|NOMOVE|NOZORDER|NOACTIVATE|FRAMECHANGED
        );
    }
}

pub fn read_current_wallpaper() -> Option<String> {
    let sub = wide("Control Panel\\Desktop");
    let value = wide("WallPaper");
    let mut buf = [0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    let mut ty = 0u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            &mut ty,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        )
    };
    if rc != 0 {
        return None;
    }
    let len = (size as usize / 2).saturating_sub(1);
    let path = String::from_utf16_lossy(&buf[..len]);
    if path.is_empty() { None } else { Some(path) }
}

#[derive(serde::Serialize)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

/// 主屏工作区（排除任务栏），物理像素。旧版用 SystemInformation.WorkingArea。
pub fn get_work_area() -> WorkArea {
    let mut rect = Rect {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            &mut rect as *mut Rect as *mut c_void,
            0,
        );
    }
    WorkArea {
        x: rect.left,
        y: rect.top,
        width: rect.right - rect.left,
        height: rect.bottom - rect.top,
    }
}

#[tauri::command]
pub fn work_area() -> WorkArea {
    get_work_area()
}

#[derive(serde::Serialize)]
pub struct WallpaperInfo {
    /// 当前桌面壁纸路径；前端用 convertFileSrc 转成 asset URL 作为 36% 融合底图。
    pub wallpaper_path: Option<String>,
}

/// 壁纸窗口启动时取原壁纸路径（与 `ORIG_WALLPAPER` 同源）。
#[tauri::command]
pub fn wallpaper_info() -> WallpaperInfo {
    WallpaperInfo {
        wallpaper_path: read_current_wallpaper(),
    }
}

/// 退出时还原原桌面壁纸。
pub fn restore_wallpaper(path: &str) {
    let mut p = wide(path);
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            p.as_mut_ptr() as *mut c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
    }
}

// ---------- 桌面图标 / 快捷方式 / 剪贴板 / Antigravity ----------

const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
const KEY_SET_VALUE: u32 = 0x0002;
const REG_DWORD: u32 = 4;
const CF_UNICODETEXT: u32 = 13;
const GMEM_MOVEABLE: u32 = 0x0002;
const SW_RESTORE: i32 = 9;
const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
const SHCNF_IDLIST: u32 = 0x0000;

fn explorer_advanced_key() -> Vec<u16> {
    wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced")
}

const HIDE_ICONS_VALUE: &str = "HideIcons";

pub fn desktop_icons_hidden() -> bool {
    let sub = explorer_advanced_key();
    let value = wide(HIDE_ICONS_VALUE);
    let mut data: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let mut ty: u32 = 0;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_DWORD,
            &mut ty,
            &mut data as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    rc == 0 && data == 1
}

pub fn set_desktop_icons_hidden(hidden: bool) -> Result<(), String> {
    let sub = explorer_advanced_key();
    let value = wide(HIDE_ICONS_VALUE);
    let mut key: isize = 0;
    let rc = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_SET_VALUE, &mut key) };
    if rc != 0 {
        return Err(format!("打开注册表失败 rc={rc}"));
    }
    let data: u32 = if hidden { 1 } else { 0 };
    let rc = unsafe {
        RegSetValueExW(
            key,
            value.as_ptr(),
            0,
            REG_DWORD,
            &data as *const u32 as *const u8,
            std::mem::size_of::<u32>() as u32,
        )
    };
    unsafe { RegCloseKey(key) };
    if rc != 0 {
        return Err(format!("写入 HideIcons 失败 rc={rc}"));
    }
    sh_change_notify();
    Ok(())
}

pub fn sh_change_notify() {
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

pub fn toggle_desktop_icons() -> Result<bool, String> {
    let next = !desktop_icons_hidden();
    set_desktop_icons_hidden(next)?;
    Ok(next)
}

/// 把文本写入 Windows 剪贴板（UTF-16）。
pub fn copy_to_clipboard(text: &str) -> bool {
    let utf16: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = utf16.len() * 2;
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let handle = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if handle.is_null() {
            CloseClipboard();
            return false;
        }
        let ptr = GlobalLock(handle) as *mut u16;
        if ptr.is_null() {
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), ptr, utf16.len());
        GlobalUnlock(handle);
        let ok = !SetClipboardData(CF_UNICODETEXT, handle).is_null();
        CloseClipboard();
        ok
    }
}

static ANTIGRAVITY_WINDOW: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

unsafe extern "system" fn enum_antigravity_cb(hwnd: Hwnd, _lparam: isize) -> i32 {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len > 0 {
        let title = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
        if title.contains("antigravity") {
            ANTIGRAVITY_WINDOW.store(hwnd, Ordering::SeqCst);
            return 0;
        }
    }
    1
}

static TASKBAR_VISIBLE: AtomicBool = AtomicBool::new(true);
static TASKBAR_FOUND: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn enum_taskbar_cb(hwnd: Hwnd, _lparam: isize) -> i32 {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
    if len > 0 {
        let class = String::from_utf16_lossy(&buf[..len as usize]);
        if class == "Shell_TrayWnd" || class == "Shell_SecondaryTrayWnd" {
            let visible = TASKBAR_VISIBLE.load(Ordering::SeqCst);
            unsafe { ShowWindow(hwnd, if visible { 5 } else { 0 }) };
            TASKBAR_FOUND.fetch_add(1, Ordering::SeqCst);
        }
    }
    1
}

/// 隐藏/显示 Windows 任务栏（主屏 + 副屏），返回找到的任务栏窗口数。
pub fn set_taskbar_visible(visible: bool) -> usize {
    TASKBAR_VISIBLE.store(visible, Ordering::SeqCst);
    TASKBAR_FOUND.store(0, Ordering::SeqCst);
    unsafe { EnumWindows(Some(enum_taskbar_cb), 0) };
    TASKBAR_FOUND.load(Ordering::SeqCst)
}

/// 找到 Antigravity 主窗口并切到前台；找不到返回 false。
pub fn focus_antigravity() -> bool {
    ANTIGRAVITY_WINDOW.store(std::ptr::null_mut(), Ordering::SeqCst);
    unsafe { EnumWindows(Some(enum_antigravity_cb), 0) };
    let hwnd = ANTIGRAVITY_WINDOW.load(Ordering::SeqCst);
    if hwnd.is_null() {
        return false;
    }
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
    true
}

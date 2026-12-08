//! 系统指标：GetSystemTimes / GlobalMemoryStatusEx / GetDiskFreeSpaceExW。
//! 与旧版 Update-Telemetry 的 CPU%、内存%、C盘余量对齐，不引入 sysinfo。

use std::sync::Mutex;
use std::time::{Duration, Instant};

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct FileTime {
    low: u32,
    high: u32,
}

impl FileTime {
    fn as_u64(self) -> u64 {
        ((self.high as u64) << 32) | self.low as u64
    }
}

#[repr(C)]
struct MemoryStatusEx {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

impl Default for MemoryStatusEx {
    fn default() -> Self {
        Self {
            length: std::mem::size_of::<Self>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetSystemTimes(
        idle_time: *mut FileTime,
        kernel_time: *mut FileTime,
        user_time: *mut FileTime,
    ) -> i32;
    fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    fn GetDiskFreeSpaceExW(
        directory_name: *const u16,
        free_bytes_available_to_caller: *mut u64,
        total_number_of_bytes: *mut u64,
        total_number_of_free_bytes: *mut u64,
    ) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn system_times() -> Option<(u64, u64, u64)> {
    let mut idle = FileTime::default();
    let mut kernel = FileTime::default();
    let mut user = FileTime::default();
    let ok = unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) };
    if ok == 0 {
        None
    } else {
        Some((idle.as_u64(), kernel.as_u64(), user.as_u64()))
    }
}

/// (idle, kernel, user) 差值 → CPU 使用率。kernel 含 idle，所以 busy = kernel - idle + user。
pub fn cpu_percent(prev: Option<(u64, u64, u64)>, cur: (u64, u64, u64)) -> u8 {
    let Some((prev_idle, prev_kernel, prev_user)) = prev else {
        return 0;
    };
    let (idle, kernel, user) = cur;
    let d_idle = idle.saturating_sub(prev_idle);
    let d_kernel = kernel.saturating_sub(prev_kernel);
    let d_user = user.saturating_sub(prev_user);
    let total = d_kernel.saturating_add(d_user);
    if total == 0 {
        return 0;
    }
    let busy = d_kernel.saturating_sub(d_idle).saturating_add(d_user);
    (busy.saturating_mul(100) / total).min(100) as u8
}

static LAST_CPU: Mutex<Option<(u64, u64, u64)>> = Mutex::new(None);

fn memory_load() -> Option<u8> {
    let mut status = MemoryStatusEx::default();
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) };
    if ok == 0 {
        None
    } else {
        Some(status.memory_load.min(100) as u8)
    }
}

fn disk_free_gb(root: &str) -> Option<f64> {
    let mut free: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(root).as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        None
    } else {
        Some((free as f64 / 1_073_741_824.0 * 10.0).round() / 10.0)
    }
}

/// 返回 (空闲 GB, 总容量 GB, 已用 GB)，供磁盘诊断快照使用。
pub(crate) fn disk_stats(root: &str) -> Option<(f64, f64, f64)> {
    let mut free: u64 = 0;
    let mut total: u64 = 0;
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide(root).as_ptr(),
            &mut free,
            &mut total,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || total == 0 {
        return None;
    }
    let gb = 1_073_741_824.0;
    let free_gb = (free as f64 / gb * 10.0).round() / 10.0;
    let total_gb = (total as f64 / gb * 10.0).round() / 10.0;
    let used_gb = ((total.saturating_sub(free)) as f64 / gb * 10.0).round() / 10.0;
    Some((free_gb, total_gb, used_gb))
}

#[derive(serde::Serialize, Debug, Clone, Copy)]
pub struct Telemetry {
    pub cpu: u8,
    pub ram: u8,
    pub c_free: f64,
    /// NVIDIA GPU 使用率；无 nvidia-smi 时为 None
    pub gpu: Option<u8>,
    /// 壁纸是否融合原桌面壁纸（托盘「切换背景风格」）
    pub blend: bool,
    /// 桌面中央外星人是否显示（托盘「隐藏 / 显示外星人」）
    pub alien: bool,
}

static GPU_CACHE: Mutex<Option<(Instant, Option<u8>)>> = Mutex::new(None);
const GPU_CACHE_TTL: Duration = Duration::from_millis(1500);

fn parse_nvidia_smi(output: &str) -> Option<u8> {
    output
        .lines()
        .next()?
        .trim()
        .parse::<u8>()
        .ok()
        .map(|value| value.min(100))
}

fn gpu_usage_uncached() -> Option<u8> {
    let candidates = [
        "nvidia-smi",
        "C:\\Windows\\System32\\nvidia-smi.exe",
        "C:\\Program Files\\NVIDIA Corporation\\NVSMI\\nvidia-smi.exe",
    ];
    for candidate in candidates {
        let mut cmd = std::process::Command::new(candidate);
        cmd.args([
            "--query-gpu=utilization.gpu",
            "--format=csv,noheader,nounits",
        ]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let Ok(output) = cmd.output() else {
            continue;
        };
        if output.status.success() {
            if let Some(value) = parse_nvidia_smi(&String::from_utf8_lossy(&output.stdout)) {
                return Some(value);
            }
        }
    }
    None
}

fn gpu_usage() -> Option<u8> {
    // 不在持锁状态下跑 nvidia-smi：子进程卡住时不能拖住所有遥测调用
    if let Ok(cache) = GPU_CACHE.lock() {
        if let Some((at, value)) = *cache {
            if at.elapsed() < GPU_CACHE_TTL {
                return value;
            }
        }
    }
    let value = gpu_usage_uncached();
    if let Ok(mut cache) = GPU_CACHE.lock() {
        *cache = Some((Instant::now(), value));
    }
    value
}

pub fn sample() -> Telemetry {
    let current = system_times();
    let cpu = {
        let mut last = LAST_CPU.lock().unwrap_or_else(|e| e.into_inner());
        let value = cpu_percent(*last, current.unwrap_or((0, 0, 0)));
        if current.is_some() {
            *last = current;
        }
        value
    };
    Telemetry {
        cpu,
        ram: memory_load().unwrap_or(0),
        c_free: disk_free_gb("C:\\").unwrap_or(0.0),
        gpu: gpu_usage(),
        blend: crate::state::WALLPAPER_BLEND.load(std::sync::atomic::Ordering::Relaxed),
        alien: crate::state::ALIEN_VISIBLE.load(std::sync::atomic::Ordering::Relaxed),
    }
}

#[tauri::command]
pub fn telemetry() -> Telemetry {
    sample()
}

#[cfg(test)]
mod tests {
    use super::cpu_percent;

    #[test]
    fn first_sample_is_zero() {
        assert_eq!(cpu_percent(None, (1, 2, 3)), 0);
    }

    #[test]
    fn no_delta_is_zero() {
        assert_eq!(cpu_percent(Some((10, 20, 30)), (10, 20, 30)), 0);
    }

    #[test]
    fn computes_busy_ratio() {
        // idle +50, kernel +100, user +100 → busy=(100-50)+100=150, total=200 → 75%
        assert_eq!(cpu_percent(Some((100, 200, 300)), (150, 300, 400)), 75);
    }

    #[test]
    fn fully_idle_is_zero() {
        assert_eq!(cpu_percent(Some((0, 0, 0)), (100, 100, 0)), 0);
    }

    #[test]
    fn parses_nvidia_smi_utilization() {
        assert_eq!(super::parse_nvidia_smi("37\n"), Some(37));
        assert_eq!(super::parse_nvidia_smi("0"), Some(0));
        assert_eq!(super::parse_nvidia_smi("101\n"), Some(100));
        assert_eq!(super::parse_nvidia_smi("N/A\n"), None);
        assert_eq!(super::parse_nvidia_smi(""), None);
    }
}

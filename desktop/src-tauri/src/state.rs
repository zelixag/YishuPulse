//! 跨窗口/托盘共享的运行时开关与奕舒状态。

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// 壁纸是否显示（托盘可开关）。
pub static WALLPAPER_ENABLED: AtomicBool = AtomicBool::new(true);

/// 是否融合原桌面壁纸（true=36% 融合，false=纯净深空）。
pub static WALLPAPER_BLEND: AtomicBool = AtomicBool::new(true);

/// 桌面中央外星人是否显示（托盘可开关）。
pub static ALIEN_VISIBLE: AtomicBool = AtomicBool::new(true);

/// 任务栏是否被本应用隐藏（托盘/快捷键切换，退出时恢复）。
pub static TASKBAR_HIDDEN: AtomicBool = AtomicBool::new(false);

/// 奕舒当前状态：0=idle, 1=thinking, 2=speaking, 3=sighing。
pub static YISHU_STATE: AtomicU8 = AtomicU8::new(0);

/// 非 idle 状态的自动回落时间（Unix 毫秒）。防止卡片被隐藏/关闭后状态卡死。
static STATE_DEADLINE_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum YishuState {
    Idle,
    Thinking,
    Speaking,
    Sighing,
}

impl YishuState {
    fn code(self) -> u8 {
        match self {
            Self::Idle => 0,
            Self::Thinking => 1,
            Self::Speaking => 2,
            Self::Sighing => 3,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Self::Thinking,
            2 => Self::Speaking,
            3 => Self::Sighing,
            _ => Self::Idle,
        }
    }
}

#[tauri::command]
pub fn set_yishu_state(state: YishuState) {
    let previous = YishuState::from_code(YISHU_STATE.load(Ordering::Relaxed));
    YISHU_STATE.store(state.code(), Ordering::Relaxed);
    if previous != state {
        crate::logging::log(&format!("state: {previous:?} -> {state:?}"));
    }
    let deadline = match state {
        YishuState::Idle => 0,
        YishuState::Thinking => now_ms() + 155_000,
        YishuState::Speaking => now_ms() + 9_200,
        YishuState::Sighing => now_ms() + 12_000,
    };
    STATE_DEADLINE_MS.store(deadline, Ordering::Relaxed);
}

#[tauri::command]
pub fn yishu_state() -> YishuState {
    let code = YISHU_STATE.load(Ordering::Relaxed);
    let deadline = STATE_DEADLINE_MS.load(Ordering::Relaxed);
    if code != 0 && deadline > 0 && now_ms() >= deadline {
        YISHU_STATE.store(0, Ordering::Relaxed);
        STATE_DEADLINE_MS.store(0, Ordering::Relaxed);
        crate::logging::log("state: 超时自动回落到 Idle");
        return YishuState::Idle;
    }
    YishuState::from_code(code)
}

#[cfg(test)]
mod tests {
    use super::YishuState;

    #[test]
    fn state_code_roundtrip() {
        for state in [
            YishuState::Idle,
            YishuState::Thinking,
            YishuState::Speaking,
            YishuState::Sighing,
        ] {
            assert_eq!(YishuState::from_code(state.code()), state);
        }
    }

    #[test]
    fn command_sets_and_reads_state() {
        super::set_yishu_state(YishuState::Thinking);
        assert_eq!(super::yishu_state(), YishuState::Thinking);
        super::set_yishu_state(YishuState::Idle);
        assert_eq!(super::yishu_state(), YishuState::Idle);
    }
}

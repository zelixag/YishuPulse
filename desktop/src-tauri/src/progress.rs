//! 任务进度状态：给前端提供「正在做什么 + 大致进度」。
//! 只做状态与估算，不参与扫描 / 搬运本身。
//! 设计见 docs/c-drive-progress.md。

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use serde::Serialize;

use crate::narrate;

/// 清理阶段权重（不含 done，对应 narrate::CLEANUP_STAGES 前 4 项）。
pub const CLEANUP_WEIGHTS: [f64; 4] = [45.0, 10.0, 20.0, 25.0];
/// 清理阶段内「大概要多久」，只用于时间估算，不影响真实阶段切换。
pub const CLEANUP_EXPECTED_SECS: [f64; 4] = [25.0, 8.0, 12.0, 40.0];
/// 搬家中「当前一项」各阶段权重（不含 done，对应 MIGRATION_STAGES 前 5 项）。
pub const MIGRATION_WEIGHTS: [f64; 5] = [5.0, 75.0, 10.0, 5.0, 5.0];
pub const MIGRATION_EXPECTED_SECS: [f64; 5] = [5.0, 30.0, 10.0, 3.0, 2.0];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CleanupProgress {
    pub active: bool,
    pub stage: String,
    pub stage_index: usize,
    pub total_stages: usize,
    pub percent: f32,
    pub narration: String,
    pub elapsed_secs: u64,
    pub stage_elapsed_secs: u64,
    pub done: bool,
    pub error: Option<String>,
}

impl Default for CleanupProgress {
    fn default() -> Self {
        Self {
            active: false,
            stage: narrate::CLEANUP_STAGES[0].to_string(),
            stage_index: 0,
            total_stages: narrate::CLEANUP_STAGES.len(),
            percent: 0.0,
            narration: String::new(),
            elapsed_secs: 0,
            stage_elapsed_secs: 0,
            done: false,
            error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MigrationProgress {
    pub active: bool,
    pub stage: String,
    pub stage_index: usize,
    pub total_stages: usize,
    pub percent: f32,
    pub narration: String,
    pub item_index: usize,
    pub item_total: usize,
    pub item_label: String,
    pub item_bytes: u64,
    pub elapsed_secs: u64,
    pub done: bool,
    pub error: Option<String>,
}

impl Default for MigrationProgress {
    fn default() -> Self {
        Self {
            active: false,
            stage: narrate::MIGRATION_STAGES[0].to_string(),
            stage_index: 0,
            total_stages: narrate::MIGRATION_STAGES.len(),
            percent: 0.0,
            narration: String::new(),
            item_index: 0,
            item_total: 0,
            item_label: String::new(),
            item_bytes: 0,
            elapsed_secs: 0,
            done: false,
            error: None,
        }
    }
}

/// 阶段内比例：按时间估算并封顶 90%，等真实阶段切换再前进。
pub fn time_within(elapsed_secs: f64, expected_secs: f64) -> f64 {
    if expected_secs <= 0.0 {
        return 0.0;
    }
    ((elapsed_secs / expected_secs) * 0.9).clamp(0.0, 0.9)
}

/// 由权重与阶段内比例算总体百分比；越界的索引按已完成处理。
pub fn stage_percent(weights: &[f64], stage_index: usize, within: f64) -> f32 {
    let total: f64 = weights.iter().sum();
    if total <= 0.0 {
        return 0.0;
    }
    let completed: f64 = weights.iter().take(stage_index.min(weights.len())).sum();
    let current = weights.get(stage_index).copied().unwrap_or(0.0) * within.clamp(0.0, 1.0);
    (((completed + current) / total) * 100.0).clamp(0.0, 100.0) as f32
}

// ---------- 状态机 ----------

struct CleanupState {
    active: bool,
    stage_index: usize,
    stage_started: Instant,
    started: Option<Instant>,
    narration: BTreeMap<String, String>,
    done: bool,
    error: Option<String>,
}

fn cleanup_state() -> &'static Mutex<CleanupState> {
    static STATE: OnceLock<Mutex<CleanupState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(CleanupState {
            active: false,
            stage_index: 0,
            stage_started: Instant::now(),
            started: None,
            narration: BTreeMap::new(),
            done: false,
            error: None,
        })
    })
}

struct MigrationState {
    active: bool,
    stage_index: usize,
    stage_started: Instant,
    started: Option<Instant>,
    item_index: usize,
    item_total: usize,
    item_label: String,
    item_bytes: u64,
    narration: BTreeMap<String, String>,
    done: bool,
    error: Option<String>,
}

fn migration_state() -> &'static Mutex<MigrationState> {
    static STATE: OnceLock<Mutex<MigrationState>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(MigrationState {
            active: false,
            stage_index: 0,
            stage_started: Instant::now(),
            started: None,
            item_index: 0,
            item_total: 0,
            item_label: String::new(),
            item_bytes: 0,
            narration: BTreeMap::new(),
            done: false,
            error: None,
        })
    })
}

pub(crate) fn cleanup_begin(question: &str) {
    crate::logging::log(&format!("progress: 清理任务开始（{question}）"));
    begin_cleanup(question, true);
}

fn begin_cleanup(question: &str, with_narrator: bool) {
    let now = Instant::now();
    if let Ok(mut state) = cleanup_state().lock() {
        *state = CleanupState {
            active: true,
            stage_index: 0,
            stage_started: now,
            started: Some(now),
            narration: narrate::fallback_cleanup(),
            done: false,
            error: None,
        };
    }
    if with_narrator {
        let prompt = narrate::cleanup_prompt(question, crate::telemetry::disk_stats("C:/"));
        narrate::spawn_narration(
            narrate::NARRATOR_SYSTEM_PROMPT,
            &narrate::CLEANUP_STAGES,
            prompt,
            25,
            |lines| {
                if let Ok(mut state) = cleanup_state().lock() {
                    state.narration.extend(lines);
                }
            },
        );
    }
}

/// 兼容直接调用 cleanup_plan（不走窗口）的场景：已有任务就不重置。
pub(crate) fn cleanup_ensure_started(question: &str) {
    let active = cleanup_state()
        .lock()
        .map(|state| state.active)
        .unwrap_or(false);
    if !active {
        cleanup_begin(question);
    }
}

pub(crate) fn cleanup_report_snapshot_phase(phase: crate::steward::SnapshotPhase) {
    match phase {
        crate::steward::SnapshotPhase::DiskStats | crate::steward::SnapshotPhase::DirSizes => {
            cleanup_report_stage("snapshot")
        }
        crate::steward::SnapshotPhase::Temp => cleanup_report_stage("temp"),
        crate::steward::SnapshotPhase::Large | crate::steward::SnapshotPhase::History => {
            cleanup_report_stage("large")
        }
    }
}

pub(crate) fn cleanup_report_stage(stage: &str) {
    let Some(index) = narrate::CLEANUP_STAGES.iter().position(|item| *item == stage) else {
        return;
    };
    if let Ok(mut state) = cleanup_state().lock() {
        if state.active && index > state.stage_index {
            state.stage_index = index;
            state.stage_started = Instant::now();
        }
    }
}

pub(crate) fn cleanup_finish() {
    crate::logging::log("progress: 清理任务完成");
    if let Ok(mut state) = cleanup_state().lock() {
        state.active = false;
        state.done = true;
        state.stage_index = narrate::CLEANUP_STAGES.len() - 1;
        state.stage_started = Instant::now();
        state.error = None;
    }
}

pub(crate) fn cleanup_fail(message: &str) {
    if let Ok(mut state) = cleanup_state().lock() {
        state.active = false;
        state.done = false;
        state.error = Some(message.to_string());
    }
}

#[tauri::command]
pub fn get_cleanup_progress() -> CleanupProgress {
    let Ok(state) = cleanup_state().lock() else {
        return CleanupProgress::default();
    };
    let elapsed = state
        .started
        .map(|start| start.elapsed().as_secs())
        .unwrap_or(0);
    let stage_elapsed = state.stage_started.elapsed().as_secs_f64();
    let stage = narrate::CLEANUP_STAGES
        .get(state.stage_index)
        .copied()
        .unwrap_or("done");
    let narration = state
        .narration
        .get(stage)
        .cloned()
        .unwrap_or_default();
    let percent = if state.done {
        100.0
    } else if state.active {
        stage_percent(
            &CLEANUP_WEIGHTS,
            state.stage_index,
            time_within(
                stage_elapsed,
                CLEANUP_EXPECTED_SECS.get(state.stage_index).copied().unwrap_or(1.0),
            ),
        )
    } else {
        0.0
    };
    CleanupProgress {
        active: state.active,
        stage: stage.to_string(),
        stage_index: state.stage_index,
        total_stages: narrate::CLEANUP_STAGES.len(),
        percent,
        narration,
        elapsed_secs: elapsed,
        stage_elapsed_secs: stage_elapsed as u64,
        done: state.done,
        error: state.error.clone(),
    }
}

pub(crate) fn migration_begin(items: &[String], dest_free_gb: f64) {
    migration_begin_inner(items, dest_free_gb, true);
}

fn migration_begin_inner(items: &[String], dest_free_gb: f64, with_narrator: bool) {
    let now = Instant::now();
    if let Ok(mut state) = migration_state().lock() {
        *state = MigrationState {
            active: true,
            stage_index: 0,
            stage_started: now,
            started: Some(now),
            item_index: 0,
            item_total: items.len(),
            item_label: String::new(),
            item_bytes: 0,
            narration: narrate::fallback_migration(),
            done: false,
            error: None,
        };
    }
    if with_narrator {
        let prompt = narrate::migration_prompt(items, dest_free_gb);
        narrate::spawn_narration(
            narrate::NARRATOR_SYSTEM_PROMPT,
            &narrate::MIGRATION_STAGES,
            prompt,
            25,
            |lines| {
                if let Ok(mut state) = migration_state().lock() {
                    state.narration.extend(lines);
                }
            },
        );
    }
}

pub(crate) fn migration_set_item(index: usize, label: &str, bytes: u64) {
    if let Ok(mut state) = migration_state().lock() {
        if state.active {
            state.item_index = index;
            state.item_label = label.to_string();
            state.item_bytes = bytes;
            state.stage_index = 0;
            state.stage_started = Instant::now();
        }
    }
}

pub(crate) fn migration_report_phase(stage: &str) {
    let Some(index) = narrate::MIGRATION_STAGES.iter().position(|item| *item == stage) else {
        return;
    };
    if let Ok(mut state) = migration_state().lock() {
        if state.active && index > state.stage_index {
            state.stage_index = index;
            state.stage_started = Instant::now();
        }
    }
}

pub(crate) fn migration_finish() {
    if let Ok(mut state) = migration_state().lock() {
        state.active = false;
        state.done = true;
        state.stage_index = narrate::MIGRATION_STAGES.len() - 1;
        state.stage_started = Instant::now();
        state.error = None;
    }
}

pub(crate) fn migration_fail(message: &str) {
    if let Ok(mut state) = migration_state().lock() {
        state.active = false;
        state.done = false;
        state.error = Some(message.to_string());
    }
}

#[tauri::command]
pub fn get_migration_progress() -> MigrationProgress {
    let Ok(state) = migration_state().lock() else {
        return MigrationProgress::default();
    };
    let elapsed = state
        .started
        .map(|start| start.elapsed().as_secs())
        .unwrap_or(0);
    let stage = narrate::MIGRATION_STAGES
        .get(state.stage_index)
        .copied()
        .unwrap_or("done");
    let narration = state.narration.get(stage).cloned().unwrap_or_default();
    let percent = if state.done {
        100.0
    } else if state.active && state.item_total > 0 && state.item_index > 0 {
        let within_part = f64::from(stage_percent(
            &MIGRATION_WEIGHTS,
            state.stage_index.min(MIGRATION_WEIGHTS.len() - 1),
            time_within(
                state.stage_started.elapsed().as_secs_f64(),
                MIGRATION_EXPECTED_SECS
                    .get(state.stage_index)
                    .copied()
                    .unwrap_or(1.0),
            ),
        )) / 100.0;
        let completed = (state.item_index.saturating_sub(1)) as f64 / state.item_total as f64;
        let current = within_part / state.item_total as f64;
        (((completed + current) * 100.0) as f32).clamp(0.0, 100.0)
    } else {
        0.0
    };
    MigrationProgress {
        active: state.active,
        stage: stage.to_string(),
        stage_index: state.stage_index,
        total_stages: narrate::MIGRATION_STAGES.len(),
        percent,
        narration,
        item_index: state.item_index,
        item_total: state.item_total,
        item_label: state.item_label.clone(),
        item_bytes: state.item_bytes,
        elapsed_secs: elapsed,
        done: state.done,
        error: state.error.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_within_is_capped_at_ninety_percent() {
        assert!((time_within(0.0, 10.0) - 0.0).abs() < f64::EPSILON);
        assert!((time_within(5.0, 10.0) - 0.45).abs() < 0.001);
        assert!((time_within(1000.0, 10.0) - 0.9).abs() < f64::EPSILON);
        assert_eq!(time_within(5.0, 0.0), 0.0);
    }

    #[test]
    fn stage_percent_is_monotonic_and_bounded() {
        let weights = [45.0, 10.0, 20.0, 25.0];
        assert_eq!(stage_percent(&weights, 0, 0.0), 0.0);
        assert!((stage_percent(&weights, 0, 1.0) - 45.0).abs() < 0.01);
        assert!((stage_percent(&weights, 1, 0.0) - 45.0).abs() < 0.01);
        assert!((stage_percent(&weights, 1, 0.5) - 50.0).abs() < 0.01);
        assert!((stage_percent(&weights, 3, 0.9) - 97.5).abs() < 0.01);
        assert_eq!(stage_percent(&weights, 4, 0.0), 100.0);
        assert_eq!(stage_percent(&weights, 0, -3.0), 0.0);
        assert_eq!(stage_percent(&[], 0, 1.0), 0.0);
    }

    #[test]
    fn cleanup_state_lifecycle() {
        begin_cleanup("测试问题", false);

        let started = get_cleanup_progress();
        assert!(started.active);
        assert_eq!(started.stage, "snapshot");
        assert!(!started.narration.is_empty(), "默认解说不应为空");

        cleanup_report_stage("temp");
        assert_eq!(get_cleanup_progress().stage, "temp");
        let percent_after_temp = get_cleanup_progress().percent;
        assert!(percent_after_temp >= 45.0);

        // 不允许回退
        cleanup_report_stage("snapshot");
        assert_eq!(get_cleanup_progress().stage, "temp");

        cleanup_report_stage("large");
        cleanup_report_stage("ai");
        let ai = get_cleanup_progress();
        assert_eq!(ai.stage, "ai");
        assert!(ai.percent >= 75.0 && ai.percent <= 100.0);

        cleanup_finish();
        let done = get_cleanup_progress();
        assert!(!done.active);
        assert!(done.done);
        assert_eq!(done.percent, 100.0);
        assert!(done.error.is_none());

        cleanup_fail("测试失败");
        let failed = get_cleanup_progress();
        assert!(!failed.active);
        assert!(!failed.done);
        assert_eq!(failed.error.as_deref(), Some("测试失败"));
    }

    #[test]
    fn migration_state_lifecycle() {
        let items = vec!["C:/a".to_string(), "C:/b".to_string()];
        migration_begin_inner(&items, 900.0, false);

        migration_set_item(1, "C:/a", 1024);
        let first = get_migration_progress();
        assert!(first.active);
        assert_eq!(first.item_index, 1);
        assert_eq!(first.item_total, 2);
        assert_eq!(first.stage, "analyzing");

        migration_report_phase("copying");
        let copying = get_migration_progress();
        assert_eq!(copying.stage, "copying");
        // 第一项 + 复制阶段，总体进度应落在 (0, 100)
        assert!(copying.percent >= 0.0 && copying.percent <= 100.0);

        migration_set_item(2, "C:/b", 2048);
        assert_eq!(get_migration_progress().stage, "analyzing");

        migration_finish();
        let done = get_migration_progress();
        assert!(!done.active);
        assert!(done.done);
        assert_eq!(done.percent, 100.0);
    }

    #[test]
    fn inactive_progress_is_safe_to_read() {
        // 不依赖执行顺序：只断言默认结构的字段
        let cleanup = CleanupProgress::default();
        assert!(!cleanup.active && !cleanup.done && cleanup.percent == 0.0);
        let migration = MigrationProgress::default();
        assert!(!migration.active && !migration.done && migration.percent == 0.0);
    }
}

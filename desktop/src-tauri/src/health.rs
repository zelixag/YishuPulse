//! 奕舒的“身体”健康监控：CPU/内存/GPU/磁盘/进程/临时文件。
//! 后台线程每 10s 采样一次；进程摘要 60s 更新，临时目录 5min 扫描。
//! 危险/自动清理动作不在这里做——这里只观察和提示，执行层仍走确认。

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::{logging, telemetry};

#[derive(serde::Serialize, Clone, Debug)]
pub struct HealthSnapshot {
    pub score: u8,
    pub cpu: u8,
    pub ram: u8,
    pub gpu: Option<u8>,
    pub c_free_gb: f64,
    pub temp_mb: u64,
    pub process_count: usize,
    pub top_memory_name: String,
    pub top_memory_mb: u64,
    pub state: String,
    pub message: String,
}

static SNAPSHOT: Mutex<Option<HealthSnapshot>> = Mutex::new(None);

fn format_mb(mb: u64) -> String {
    if mb >= 1024 {
        format!("{:.1}GB", mb as f64 / 1024.0)
    } else {
        format!("{mb}MB")
    }
}

fn health_score(cpu: u8, ram: u8, c_free: f64, temp_mb: u64) -> u8 {
    let mut score = 100i32;
    if c_free < 5.0 {
        score -= 70;
    } else if c_free < 15.0 {
        score -= 40;
    } else if c_free < 30.0 {
        score -= 15;
    }
    if ram >= 95 {
        score -= 35;
    } else if ram >= 85 {
        score -= 22;
    } else if ram >= 75 {
        score -= 10;
    }
    if cpu >= 95 {
        score -= 30;
    } else if cpu >= 85 {
        score -= 20;
    } else if cpu >= 70 {
        score -= 8;
    }
    if temp_mb >= 4096 {
        score -= 15;
    } else if temp_mb >= 1024 {
        score -= 6;
    }
    score.clamp(0, 100) as u8
}

fn classify(cpu: u8, ram: u8, c_free: f64, temp_mb: u64) -> (u8, &'static str, String) {
    let score = health_score(cpu, ram, c_free, temp_mb);
    let (state, advice) = if score >= 85 {
        ("good", "状态不错")
    } else if score >= 65 {
        ("attention", "可以找时间吐纳")
    } else if score >= 40 {
        ("warning", "建议尽快清理")
    } else {
        ("critical", "需要马上处理")
    };
    (
        score,
        state,
        format!(
            "身体评分 {score}/100 · {advice} · C盘余 {c_free:.1}G · 内存 {ram}% · 临时 {}",
            format_mb(temp_mb)
        ),
    )
}

fn dir_size_bytes(path: &Path, budget: &mut usize) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    let mut total = 0u64;
    for entry in entries.flatten() {
        if *budget == 0 {
            break;
        }
        *budget -= 1;
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            total += dir_size_bytes(&entry.path(), budget);
        } else {
            total += meta.len();
        }
    }
    total
}

fn temp_size_mb() -> u64 {
    let Some(temp) = std::env::var_os("TEMP").map(PathBuf::from) else {
        return 0;
    };
    let mut budget = 50_000usize;
    dir_size_bytes(&temp, &mut budget) / 1_048_576
}

fn process_summary() -> (usize, String, u64) {
    let script = "[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false; $top=Get-Process | Where-Object { $_.ProcessName -notin @('Memory Compression','vmmem','System','Registry','Idle') } | Sort-Object WorkingSet64 -Descending | Select-Object -First 1; $count=(Get-Process | Measure-Object).Count; '{0}|{1}|{2}' -f $top.ProcessName, [math]::Round($top.WorkingSet64/1MB), $count";
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let Ok(output) = cmd.output() else {
        return (0, String::new(), 0);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let line = text.trim();
    let parts: Vec<&str> = line.splitn(3, '|').collect();
    if parts.len() != 3 {
        return (0, String::new(), 0);
    }
    let name = parts[0].trim().to_string();
    let mb = parts[1].trim().parse::<u64>().unwrap_or(0);
    let count = parts[2].trim().parse::<usize>().unwrap_or(0);
    (count, name, mb)
}

/// 启动后台监控线程；在 setup 中调用一次。
pub fn start_monitor() {
    std::thread::spawn(|| {
        let mut temp_due = Instant::now();
        let mut proc_due = Instant::now();
        let mut temp_mb = 0u64;
        let mut process_count = 0usize;
        let mut top_name = String::new();
        let mut top_mb = 0u64;
        let mut last_state = String::new();
        let mut prev_cpu: Option<(u64, u64, u64)> = None;

        loop {
            let now = Instant::now();
            if now >= temp_due {
                temp_mb = temp_size_mb();
                temp_due = now + Duration::from_secs(300);
            }
            if now >= proc_due {
                let (count, name, mb) = process_summary();
                process_count = count;
                top_name = name;
                top_mb = mb;
                proc_due = now + Duration::from_secs(60);
            }

            // 健康监控用自己的 10s CPU 窗口，避免和卡片/壁纸的 2s 采样互相打断导致 100% 抖动
            let current_times = telemetry::system_times();
            let health_cpu = telemetry::cpu_percent(prev_cpu, current_times.unwrap_or((0, 0, 0)));
            if current_times.is_some() {
                prev_cpu = current_times;
            }

            let t = telemetry::sample();
            let (score, state, message) = classify(health_cpu, t.ram, t.c_free, temp_mb);
            if state != last_state {
                logging::log(&format!(
                    "health: {state} score={score} cpu={} ram={} c_free={} temp_mb={} processes={} top={top_name} {top_mb}MB | {message}",
                    health_cpu, t.ram, t.c_free, temp_mb, process_count
                ));
                last_state = state.to_string();
            }

            let snapshot = HealthSnapshot {
                score,
                cpu: health_cpu,
                ram: t.ram,
                gpu: t.gpu,
                c_free_gb: t.c_free,
                temp_mb,
                process_count,
                top_memory_name: top_name.clone(),
                top_memory_mb: top_mb,
                state: state.to_string(),
                message,
            };
            if let Ok(mut guard) = SNAPSHOT.lock() {
                *guard = Some(snapshot);
            }

            std::thread::sleep(Duration::from_secs(10));
        }
    });
}

#[tauri::command]
pub fn health_snapshot() -> Option<HealthSnapshot> {
    SNAPSHOT
        .lock()
        .ok()
        .and_then(|guard| guard.as_ref().cloned())
}

#[cfg(test)]
mod tests {
    use super::{classify, dir_size_bytes};

    #[test]
    fn classifies_health_states() {
        assert_eq!(classify(10, 40, 150.0, 10).0, 100);
        assert_eq!(classify(10, 40, 150.0, 10).1, "good");
        assert_eq!(classify(90, 60, 80.0, 600).1, "attention");
        assert_eq!(classify(50, 60, 10.0, 100).1, "warning");
        assert_eq!(classify(50, 60, 4.0, 100).1, "critical");
    }

    #[test]
    fn sums_directory_bytes() {
        let base = std::env::temp_dir().join(format!(
            "yishu-health-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a.bin"), vec![0u8; 10]).unwrap();
        std::fs::write(base.join("sub").join("b.bin"), vec![0u8; 20]).unwrap();
        let mut budget = 100;
        assert_eq!(dir_size_bytes(&base, &mut budget), 30);
        let _ = std::fs::remove_dir_all(&base);
    }
}

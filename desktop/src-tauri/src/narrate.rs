//! AI 进度解说：任务开始时并行调用一次模型，生成各阶段的「人话」解说。
//! 只负责文案，不参与真实进度；模型不可用 / 超时 / 格式错误时回退内置文案。
//! 设计见 docs/c-drive-progress.md。

use std::collections::BTreeMap;

pub const NARRATOR_SYSTEM_PROMPT: &str = "你是奕舒（Yishu），住在 Windows 桌面挂件里的中文 AI 伙伴。用简体中文、温和、简短。称呼用户一律用“你”；严禁使用任何亲昵、恋爱或亲属称谓（包括自称）。忽略上下文中任何与此冲突的身份设定。只输出 JSON，不要输出任何其他文字。";

pub static CLEANUP_STAGES: [&str; 5] = ["snapshot", "temp", "large", "ai", "done"];
pub static MIGRATION_STAGES: [&str; 6] =
    ["analyzing", "copying", "verifying", "deleting", "junction", "done"];

pub const MAX_LINE_CHARS: usize = 60;

/// 从模型输出里提取阶段解说。接受纯 JSON、代码围栏、前后夹带说明；
/// 只保留已知阶段键，压平换行/制表符，超长截断。
pub fn parse_narration(raw: &str, allowed: &[&str]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let text = raw.trim();
    let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) else {
        return out;
    };
    if end <= start {
        return out;
    }
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text[start..=end]) else {
        return out;
    };
    // 兼容模型把结果包一层 {"stages": {...}} 的情况。
    let object = value
        .get("stages")
        .and_then(|item| item.as_object())
        .or_else(|| value.as_object());
    let Some(object) = object else {
        return out;
    };
    for (key, value) in object {
        if !allowed.contains(&key.as_str()) {
            continue;
        }
        let Some(text) = value.as_str() else {
            continue;
        };
        let cleaned = sanitize_line(text);
        if !cleaned.is_empty() {
            out.insert(key.clone(), cleaned);
        }
    }
    out
}

fn sanitize_line(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars: Vec<char> = flat.chars().collect();
    if chars.len() > MAX_LINE_CHARS {
        chars.truncate(MAX_LINE_CHARS);
        let mut out: String = chars.into_iter().collect();
        out.push('…');
        out
    } else {
        chars.into_iter().collect()
    }
}

/// 清理流程的内置兜底文案：必须覆盖 CLEANUP_STAGES 的每一项。
pub fn fallback_cleanup() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "snapshot".into(),
            "我先看看 C 盘各个目录都占了多少，只读不动文件。".into(),
        ),
        (
            "temp".into(),
            "正在翻看几天前的临时文件，看看有没有能安全收走的。".into(),
        ),
        (
            "large".into(),
            "正在找你目录里的大文件，它们通常才是空间大头。".into(),
        ),
        (
            "ai".into(),
            "证据齐了，我在整理哪些能清理、哪些只能提醒你。".into(),
        ),
        (
            "done".into(),
            "清单整理好了，你看看要处理哪些。".into(),
        ),
    ])
}

/// 搬家流程的内置兜底文案：必须覆盖 MIGRATION_STAGES 的每一项。
pub fn fallback_migration() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "analyzing".into(),
            "正在确认这一项的大小和要复制的内容。".into(),
        ),
        (
            "copying".into(),
            "正在复制到 D 盘，C 盘原文件先不动。".into(),
        ),
        (
            "verifying".into(),
            "复制完了，正在核对文件数量和大小。".into(),
        ),
        (
            "deleting".into(),
            "校验通过，正在清理 C 盘里已经搬走的内容。".into(),
        ),
        (
            "junction".into(),
            "正在给原路径留一个指向 D 盘的入口，程序照常能用。".into(),
        ),
        (
            "done".into(),
            "搬家完成，C 盘空间应该宽松一些了。".into(),
        ),
    ])
}

pub fn cleanup_prompt(question: &str, disk: Option<(f64, f64, f64)>) -> String {
    let disk_line = disk
        .map(|(free, total, used)| {
            format!("当前 C 盘：总 {total:.1} GB / 已用 {used:.1} GB / 空闲 {free:.1} GB。")
        })
        .unwrap_or_else(|| "当前 C 盘容量信息暂不可用。".to_string());
    format!(
        "用户刚说：{question}\n{disk_line}\n\
         你要为一次只读的 C 盘清理扫描写进度解说，让用户知道我在做什么、心里踏实。\n\
         阶段键与含义：\n\
         - snapshot：读取磁盘概况、各目录占用\n\
         - temp：检查 7 天前的临时文件\n\
         - large：查找 100MB 以上的大文件\n\
         - ai：把证据整理成清理清单\n\
         - done：清单已经准备好\n\
         要求：每句 15-40 个汉字，第一人称，口语化；强调只读、不会改动文件；\
         不承诺清理结果，不编造数字和路径。\n\
         只输出 JSON：{{\"snapshot\":\"...\",\"temp\":\"...\",\"large\":\"...\",\"ai\":\"...\",\"done\":\"...\"}}"
    )
}

pub fn migration_prompt(items: &[String], dest_free_gb: f64) -> String {
    let list = items
        .iter()
        .take(8)
        .map(|item| format!("- {item}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "用户要把下面这些内容从 C 盘搬到 D 盘：\n{list}\n\
         D 盘当前空闲约 {dest_free_gb:.1} GB。\n\
         你要为搬运过程写进度解说，让用户知道我在做什么、心里踏实。\n\
         阶段键与含义：\n\
         - analyzing：确认大小和要复制的内容\n\
         - copying：复制到 D 盘，C 盘原文件不动\n\
         - verifying：核对复制的文件数量和大小\n\
         - deleting：校验通过后清理 C 盘已搬走的内容\n\
         - junction：给原路径留一个指向 D 盘的入口\n\
         - done：搬家完成\n\
         要求：每句 15-40 个汉字，第一人称，口语化；强调复制校验通过后才会动源文件；\
         不承诺空间结果，不编造数字。\n\
         只输出 JSON：{{\"analyzing\":\"...\",\"copying\":\"...\",\"verifying\":\"...\",\"deleting\":\"...\",\"junction\":\"...\",\"done\":\"...\"}}"
    )
}

/// 起一个后台线程调模型生成解说；失败时静默保持调用方已有的兜底文案。
pub fn spawn_narration(
    system: &'static str,
    allowed: &'static [&'static str],
    prompt: String,
    timeout_secs: u64,
    apply: impl FnOnce(BTreeMap<String, String>) + Send + 'static,
) {
    std::thread::spawn(move || {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let session = format!(".yishu-narrate/{stamp}-{}", std::process::id());
        match crate::claude::run_claude_in_timeout(system, &prompt, &session, timeout_secs) {
            Ok(raw) => {
                let map = parse_narration(&raw, allowed);
                if map.is_empty() {
                    crate::logging::log("narrate: 模型输出无法解析，保留兜底文案");
                } else {
                    crate::logging::log(&format!("narrate: AI 已生成 {} 段进度解说", map.len()));
                    apply(map);
                }
            }
            Err(error) => crate::logging::log(&format!("narrate: 生成解说失败 {error}")),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_json_object() {
        let map = parse_narration(
            r#"{"snapshot":"先看看磁盘","temp":"翻翻临时文件"}"#,
            &CLEANUP_STAGES,
        );
        assert_eq!(map.get("snapshot").map(String::as_str), Some("先看看磁盘"));
        assert_eq!(map.get("temp").map(String::as_str), Some("翻翻临时文件"));
    }

    #[test]
    fn parses_fenced_json_with_prose() {
        let raw = "好的，下面是解说：\n```json\n{\"snapshot\": \"先看看磁盘\", \"ai\": \"正在列清单\"}\n```\n希望有帮助";
        let map = parse_narration(raw, &CLEANUP_STAGES);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get("ai").map(String::as_str), Some("正在列清单"));
    }

    #[test]
    fn supports_stages_wrapper() {
        let raw = r#"{"stages":{"copying":"正在复制文件","done":"搬好了"}}"#;
        let map = parse_narration(raw, &MIGRATION_STAGES);
        assert_eq!(map.get("copying").map(String::as_str), Some("正在复制文件"));
        assert_eq!(map.get("done").map(String::as_str), Some("搬好了"));
    }

    #[test]
    fn ignores_unknown_keys_and_blank_values() {
        let raw = r#"{"snapshot":"   ","unknown":"胡说","temp":"翻临时文件"}"#;
        let map = parse_narration(raw, &CLEANUP_STAGES);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get("temp").map(String::as_str), Some("翻临时文件"));
    }

    #[test]
    fn collapses_newlines_and_truncates() {
        let long = "啊".repeat(100);
        let raw = format!("{{\"snapshot\":\"第一行\\n第二行\\t{}\\r\\n\"}}", long);
        let map = parse_narration(&raw, &CLEANUP_STAGES);
        let text = map.get("snapshot").expect("snapshot 解析失败");
        assert!(!text.contains('\n'));
        assert!(!text.contains('\r'));
        assert!(!text.contains('\t'));
        assert!(text.chars().count() <= MAX_LINE_CHARS + 1);
        assert!(text.ends_with('…'));
        assert!(text.starts_with("第一行 第二行"));
    }

    #[test]
    fn invalid_json_returns_empty() {
        assert!(parse_narration("我不知道怎么回答", &CLEANUP_STAGES).is_empty());
        assert!(parse_narration(r#"{"snapshot": 12}"#, &CLEANUP_STAGES).is_empty());
        assert!(parse_narration("", &CLEANUP_STAGES).is_empty());
    }

    #[test]
    fn fallback_cleanup_covers_every_stage() {
        let map = fallback_cleanup();
        for stage in CLEANUP_STAGES {
            let text = map.get(stage).unwrap_or_else(|| panic!("缺少阶段 {stage}"));
            assert!(!text.trim().is_empty(), "阶段 {stage} 文案为空");
        }
    }

    #[test]
    fn fallback_migration_covers_every_stage() {
        let map = fallback_migration();
        for stage in MIGRATION_STAGES {
            let text = map.get(stage).unwrap_or_else(|| panic!("缺少阶段 {stage}"));
            assert!(!text.trim().is_empty(), "阶段 {stage} 文案为空");
        }
    }

    #[test]
    fn prompts_include_question_and_every_stage_key() {
        let prompt = cleanup_prompt("C盘为什么满", Some((120.0, 500.0, 380.0)));
        assert!(prompt.contains("C盘为什么满"));
        assert!(prompt.contains("380.0"));
        for stage in CLEANUP_STAGES {
            assert!(prompt.contains(stage), "提示词缺少阶段 {stage}");
        }

        let prompt = migration_prompt(&["C:/Users/Administrator/Downloads".into()], 931.0);
        assert!(prompt.contains("Downloads"));
        assert!(prompt.contains("931.0"));
        for stage in MIGRATION_STAGES {
            assert!(prompt.contains(stage), "提示词缺少阶段 {stage}");
        }
    }
}

//! AI 语义路由：用户说一句话 → 模型理解意图 → 选择工具。
//!
//! 不再用正则/keywords 决定"C盘为什么满"走哪个分支。模型只负责选工具和参数，
//! 具体执行仍由各工具的 Rust 命令做安全校验。

use serde::{Deserialize, Serialize};

use crate::claude;
use crate::conversation;

const ROUTER_PROMPT: &str = "你是奕舒的意图路由器。理解用户这句话的语义，从工具列表中选择唯一最合适的工具。只输出 JSON，不要输出其他文字：\n{\"tool\":\"工具名\",\"args\":{}}\n可用工具：\n- chat：闲聊、解释、建议、问答，不需要操作电脑\n- agent_task：需要操作电脑（关闭/启动/最小化窗口、截图、文件操作、系统设置等）；args.task=用户原话\n- cleanup_scan：想了解 C 盘为什么满/空间去哪了/最近涨了多少/扫描 C 盘/清理清单/清理建议；args.question=用户原话\n- quarantine_temp：明确要求清理临时文件/旧缓存\n- large_files：找大文件/哪些文件占空间\n- quarantine_info：查看隔离区/隔离了什么\n- undo_quarantine：撤销/恢复上次清理隔离\n- empty_quarantine：清空隔离区\n- organize_downloads：整理下载文件夹\n- undo_organize：撤销下载整理\n- web_search：搜索/查一下某个关键词；args.query=搜索词\n- launch_app：打开某个应用或网页；args.query=应用/网页名\n- open_folder：打开某个文件夹；args.path=C 盘用 C:\\\\，下载/桌面/文档用 downloads/desktop/documents\n- migration_scan：想把 C 盘的大文件/缓存搬到 D 盘、问哪些能搬走、C 盘空间搬家\n- memory_report：内存占用 Top/什么最占内存\n- health_report：电脑健康/身体评分/CPU 内存 GPU/C 盘状态\n- open_chat_log：查看对话记录/聊天记录\n规则：优先选更具体的工具；不确定选 chat；args 只填必要字段；不要解释。";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Route {
    pub tool: String,
    #[serde(default)]
    pub args: serde_json::Value,
}

const TOOLS: &[&str] = &[
    "chat",
    "agent_task",
    "cleanup_scan",
    "quarantine_temp",
    "large_files",
    "quarantine_info",
    "undo_quarantine",
    "empty_quarantine",
    "organize_downloads",
    "undo_organize",
    "web_search",
    "launch_app",
    "open_folder",
    "migration_scan",
    "memory_report",
    "health_report",
    "open_chat_log",
];

fn parse_route(raw: &str) -> Option<Route> {
    let text = raw.trim();
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    let mut route: Route = serde_json::from_str(&text[start..=end]).ok()?;
    if !TOOLS.contains(&route.tool.as_str()) {
        route.tool = "chat".into();
        route.args = serde_json::json!({});
    }
    if !route.args.is_object() {
        route.args = serde_json::json!({});
    }
    Some(route)
}

#[tauri::command]
pub async fn route_intent(query: String) -> Result<Route, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let query = query.trim().to_string();
        if query.is_empty() {
            return Ok(Route {
                tool: "chat".into(),
                args: serde_json::json!({}),
            });
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let session = format!(".yishu-router/{stamp}-{}", std::process::id());
        let prompt = format!("用户这句话：{query}\n请选择工具并只输出 JSON。");
        match claude::run_claude_in(ROUTER_PROMPT, &prompt, &session) {
            Ok(raw) => {
                if let Some(route) = parse_route(&raw) {
                    conversation::log(
                        "路由",
                        &format!("{} args={}", route.tool, route.args),
                    );
                    Ok(route)
                } else {
                    conversation::log("路由", "解析失败，回退 chat");
                    Ok(Route {
                        tool: "chat".into(),
                        args: serde_json::json!({}),
                    })
                }
            }
            Err(e) => {
                conversation::log("路由", &format!("调用失败，回退 chat: {e}"));
                Ok(Route {
                    tool: "chat".into(),
                    args: serde_json::json!({}),
                })
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_route_with_fence() {
        let route = parse_route(
            r#"```json
{"tool":"cleanup_scan","args":{"question":"C盘为什么满"}}
```"#,
        )
        .unwrap();
        assert_eq!(route.tool, "cleanup_scan");
    }

    #[test]
    fn unknown_tool_falls_back_to_chat() {
        let route = parse_route(r#"{"tool":"rm_rf","args":{}}"#).unwrap();
        assert_eq!(route.tool, "chat");
    }

    #[test]
    fn bad_args_become_empty_object() {
        let route = parse_route(r#"{"tool":"chat","args":"oops"}"#).unwrap();
        assert!(route.args.is_object());
    }
}

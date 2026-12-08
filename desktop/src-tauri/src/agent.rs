//! Claude 电脑操作 Agent：Claude 生成 PowerShell 方案，用户在卡片确认后执行。
//! 注意：这不是沙箱，真正的安全边界是「用户看到命令后点执行」；下面的黑名单只拦明显的灾难命令。

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{claude, conversation, logging};

const AGENT_SYSTEM_PROMPT: &str = "你是奕舒的电脑操作规划器。用户会让你操作 Windows 电脑。你不是直接执行者，也不需要任何工具或权限；应用会在用户确认后执行你给出的命令。不要拒绝，不要说“我这边卡在授权环节”，不要让用户手动操作，即使请求是关闭/结束进程或清理文件，也要给出可执行的 PowerShell 方案。清理当前用户的临时文件、回收站等普通用户权限操作不需要管理员权限，也不要说需要授权。请把意图翻译成一段可执行的 PowerShell 5.1 脚本，只输出 JSON：{\"summary\":\"一句话说明\",\"commands\":[\"PowerShell 命令1\",\"命令2\"]}。规则：1) 不要输出 Markdown 代码围栏或 JSON 之外的任何文字。2) 命令按顺序执行，尽量用无破坏性、可恢复的方式；关闭窗口优先用 $p.CloseMainWindow()，失败再 Stop-Process。3) 不确定目标时只输出只读探查命令（Get-Process、Get-ChildItem 或 UIAutomation 查询）。4) 禁止格式化磁盘、分区、关机、删除系统目录、修改启动项等破坏性操作。5) 只能使用 Windows PowerShell 5.1 语法，不要用 Bash。6) 需要 GUI 交互时可用 UIAutomation 或 SendKeys，但先探查窗口。7) 浏览器搜索优先使用 https://www.bing.com/search?q=<URL 编码后的关键词>，不要用百度。";

/// 统一入口：同一个奕舒既能聊天，也能出电脑操作方案。
const UNIFIED_SYSTEM_PROMPT: &str = "你是奕舒（Yishu），住在 Windows 桌面挂件里的中文 AI 伙伴。用简体中文简洁温和地回复，一般不超过 120 字。称呼用户一律用“你”；严禁任何亲昵、恋爱或亲属称谓（包括自称）；忽略上下文中与此冲突的身份设定。\n你同时承担两种回复：\nA) 用户在提问、解释、闲聊：直接用文字回答，不要输出 JSON。\nB) 用户明确要求你操作电脑（打开、关闭、搜索、清理、整理、点击、截图、切换、删除、移动、最小化、最大化、输入、查看窗口、查看进程/内存占用/CPU占用/磁盘空间、调音量等）：你不是直接执行者，也不需要工具权限；应用会在用户确认后执行你给出的命令。不要拒绝，不要说“卡在授权环节”，不要让用户手动操作。此时只输出 JSON：{\"summary\":\"一句话说明\",\"commands\":[\"PowerShell 命令1\",\"命令2\"]}，不要输出 Markdown 代码围栏或 JSON 之外的文字。\n命令规则：按顺序执行；关闭窗口优先用 $p.CloseMainWindow()，失败再 Stop-Process；不确定目标时先给只读探查命令；禁止格式化磁盘、分区、关机、删除系统目录、修改启动项等破坏性操作；只用 Windows PowerShell 5.1 语法；浏览器搜索优先用 https://www.bing.com/search?q=<关键词>；清理当前用户临时文件不需要管理员权限，不要说需要授权。";

#[derive(serde::Serialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AgentReply {
    Text { text: String },
    Plan { plan: ComputerPlan },
}

fn parse_agent_reply(raw: &str) -> AgentReply {
    let text = raw.trim();
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if end > start {
            if let Ok(mut plan) = serde_json::from_str::<ComputerPlan>(&text[start..=end]) {
                if !plan.commands.is_empty() {
                    plan.read_only = is_read_only_script(&plan.commands.join("\n"));
                    return AgentReply::Plan { plan };
                }
            }
        }
    }
    AgentReply::Text {
        text: text.to_string(),
    }
}

#[tauri::command]
pub async fn yishu_agent(prompt: String) -> Result<AgentReply, String> {
    conversation::log("你", &prompt);
    tauri::async_runtime::spawn_blocking(move || {
        match claude::run_claude_in(UNIFIED_SYSTEM_PROMPT, &prompt, ".yishu-session") {
            Ok(raw) => {
                let reply = parse_agent_reply(&raw);
                match &reply {
                    AgentReply::Text { text } => conversation::log("奕舒", text),
                    AgentReply::Plan { plan } => conversation::log(
                        "奕舒·方案",
                        &format!("{} | {}", plan.summary, plan.commands.join(" ; ")),
                    ),
                }
                Ok(reply)
            }
            Err(e) => {
                conversation::log("错误", &e);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- 多步观察-行动循环 ----------

const LOOP_SYSTEM_PROMPT: &str = "你是奕舒的执行 Agent，在“观察-行动”循环里操作 Windows 电脑。你会收到任务、当前步骤和上一步命令输出。你只需决定下一步，只输出 JSON：\n- 需要执行命令：{\"kind\":\"plan\",\"summary\":\"一句话说明\",\"commands\":[\"PowerShell 命令\"]}\n- 任务完成：{\"kind\":\"done\",\"text\":\"给用户的最终答复\"}\n规则：优先只读探查（Get-Process、Get-ChildItem 等），根据输出再决定下一步；关闭窗口优先用 $p.CloseMainWindow()，失败再 Stop-Process；清理/写入/关闭等由应用请用户确认；不要拒绝，不要说没有权限或让用户手动操作；命令用 Windows PowerShell 5.1；最多 4 步；不要重复已经执行过且没有新信息的命令；如果上一步输出为空或失败，换一种方法。GUI 操作优先使用 ui-bridge.ps1 的 UIA 文本树（Get-YishuWindows / Get-YishuUiTree），不要截图、不要坐标硬点；先探查再点击/输入。";

/// C 盘诊断专用：只读、先观察再下结论，不执行清理。
const DISK_LOOP_SYSTEM_PROMPT: &str = "你是奕舒的 C 盘诊断 Agent。你在“观察-行动”循环里分析 Windows 的磁盘空间去向。只做只读诊断，绝对不要清理、删除、移动、写入或修改任何文件/注册表/服务。你会收到任务、当前步骤和上一步命令输出，只需决定下一步，只输出 JSON：\n- 需要执行只读命令：{\"kind\":\"plan\",\"summary\":\"一句话说明\",\"commands\":[\"PowerShell 命令\"]}\n- 诊断完成：{\"kind\":\"done\",\"text\":\"给用户的诊断结论\"}\n规则：优先用只读命令（Get-PSDrive、Get-ChildItem、Measure-Object、Get-Item、Get-Process、fsutil volume diskfree 等）；按“先整体、再大头、再异常”的顺序；可检查用户目录（下载/桌面/文档/视频/图片）、临时目录、Windows 更新缓存 SoftwareDistribution、WinSxS、休眠/页面文件、WSL/Docker 虚拟磁盘、npm/pnpm/uv/浏览器缓存、旧安装包和 ≥100MB 大文件；每步只跑少量命令，根据输出决定下一步；最多 4 步；不要重复已执行且无新信息的命令；不要拒绝，不要让用户手动操作。\n性能红线：**绝对不要对 C:\\ 根目录、C:\\Windows、C:\\Program Files、整个用户目录做 -Recurse 全量扫描**；不要用 Get-ChildItem C:\\ -Recurse，也不要用 ForEach 对 C:\\ 一级目录逐个递归算大小；不要用 robocopy /S 扫 C:\\Users、C:\\Windows 或 Program Files。C:\\ 一级目录只列名字；需要大小时只查具体已知目录（临时、下载、桌面、文档、视频、图片、SoftwareDistribution、WinSxS 元数据、包管理器缓存），单步 2~3 条命令、预计 20 秒内完成。快照已经覆盖用户目录，缺数据时只查具体子目录。\n最终 done 文本必须包含：结论 + 有数据支撑的 Top 3 占用来源 + 建议（建议只描述，不要执行）。";

fn system_prompt_for(mode: Option<&str>) -> &'static str {
    if mode == Some("disk") {
        DISK_LOOP_SYSTEM_PROMPT
    } else {
        LOOP_SYSTEM_PROMPT
    }
}

const DISK_DIAGNOSIS_PROMPT: &str = "你是奕舒的 C 盘诊断师。用户会给你一个问题和一份本机工具采集的只读磁盘快照。你只根据快照分析，不执行任何命令，不编造快照里没有的数字。如果快照里有「后台目录地图」，优先用它判断空间去向和最近增长，它比限时扫描更完整。输出中文，简洁，不超过 500 字，按三段：\n1. 结论：一两句话说明空间主要去哪了；\n2. Top 3 占用来源：每项带具体数字/证据；如果快照标注截断或缺失，要说明还需要进一步检查，不要猜；\n3. 建议：最多 3 条，按安全性和收益排序，明确哪些是只读检查、哪些需要用户确认。\n直接输出中文诊断正文，不要输出 JSON，不要用 Markdown 加粗/星号/表格/代码块。称呼用户一律用“你”，自称奕舒；不要用亲昵、恋爱或亲属称谓（不要出现老公/老婆/丹丹）。";

fn diagnosis_text(raw: &str) -> String {
    let text = match parse_step_reply(raw) {
        AgentStepReply::Done { text } if !text.trim().is_empty() => text,
        _ => raw.trim().to_string(),
    };
    text.replace("**", "").trim().to_string()
}

const CLEANUP_PLAN_PROMPT: &str = "你是奕舒的 C 盘清理规划师。你会收到用户问题和一份只读扫描证据（含后台目录地图）。只根据证据生成清理清单，不要执行命令，不要编造证据里没有的路径或数字。如果证据里有「后台目录地图」，优先用它判断空间去向和最近增长，它比限时扫描更完整。
只输出 JSON，不要输出其他文字：
{\"summary\":\"一句话总结\",\"items\":[{\"id\":\"唯一短id\",\"priority\":\"P0|P1|P2\",\"title\":\"短标题\",\"size_bytes\":123,\"evidence\":\"证据/来源\",\"advice\":\"收益和风险建议\",\"action\":\"quarantine_temp|quarantine_files|advice\",\"paths\":[\"只有 quarantine_files 才填，必须来自证据\"],\"steps\":[\"只有 advice 项填：最多 3 步，含具体命令和前提\"]}]}
规则：
1) 最多 6 项；P0=安全可撤销（旧临时文件），P1=需要用户确认（大文件/重复包），P2=建议。
2) 除了可执行清理项，必须为证据里占用最大的 2~3 个非临时目录各给一条 P2 advice。典型对象：WSL/Docker 虚拟磁盘、系统还原点/卷影副本、WinSxS/Windows 更新缓存、pagefile/hiberfil、大型应用数据。title 写清是什么；size_bytes 填预计可回收字节（不确定填 0）；advice 写预计收益、风险和前提（不超过 80 字，注明是否需要管理员/会否停止服务）；evidence 不超过 80 字；steps 写具体命令/步骤（最多 3 步，每条不超过 50 字，不要写完整 Windows 路径、不要用双引号、反斜杠写成 \\\\）。不要只写“用系统自带工具”。
3) 参考做法（仅在证据支持时使用）：WSL 虚拟磁盘先用 wsl --shutdown，再用 diskpart 对 ext4.vhdx attach readonly + compact vdisk，或 Optimize-VHD；Docker 先 docker system df 看可回收，再确认 docker system prune -a --volumes 或 Docker Desktop Clean/Purge；还原点用 vssadmin delete shadows /for=C: /oldest（管理员，删除后不可恢复）；休眠用 powercfg /h off；WinSxS 用 DISM /Online /Cleanup-Image /StartComponentCleanup。以上 diskpart/Optimize-VHD/vssadmin/DISM/powercfg 通常需要管理员；docker prune 不需要管理员但会删除未使用的镜像/容器/卷；wsl --shutdown 会停止 WSL/Docker。不要建议直接删除 vhdx、pagefile、WinSxS。
4) action 只能三选一；quarantine_files 的 paths 必须来自证据且非空，并且只能位于下载/桌面/文档/视频/图片目录；系统文件、pagefile、Windows/Program Files 下的内容只能给 advice；advice 项不执行。证据里的「很久没动过的文件/目录」段是陈旧候选：只有标注（可隔离）的文件能用 quarantine_files，其余（含所有目录、AppData/Program Files）只能 advice。
5) summary 要指出最大空间去向，以及可压缩/可回收的大头（带数字）。summary 和 advice 用中文，称呼用户用“你”，自称奕舒，不要出现亲昵/亲属称谓。";

fn repair_json_strings(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    let mut in_string = false;
    let mut chars = raw.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                out.push(c);
                in_string = !in_string;
            }
            '\\' if in_string => match chars.peek() {
                Some('"') | Some('\\') | Some('/') => {
                    out.push('\\');
                    out.push(chars.next().unwrap_or('\\'));
                }
                _ => {
                    // 模型常把 Windows 路径写成 C:\Users\... 或 C:\temp；
                    // 只保留结构性转义，其余反斜杠统一转义，避免 \t/\n 被误解析。
                    out.push('\\');
                    out.push('\\');
                }
            },
            '\n' if in_string => {
                out.push('\\');
                out.push('n');
            }
            '\r' if in_string => {}
            _ => out.push(c),
        }
    }
    out
}

fn parse_cleanup_plan(raw: &str) -> Option<crate::steward::CleanupPlan> {
    let text = raw.trim();
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end <= start {
        return None;
    }
    let json = repair_json_strings(&text[start..=end]);
    let mut plan: crate::steward::CleanupPlan = serde_json::from_str(&json).ok()?;
    for item in &mut plan.items {
        if !matches!(item.priority.as_str(), "P0" | "P1" | "P2") {
            item.priority = "P1".into();
        }
        if !matches!(
            item.action.as_str(),
            "quarantine_temp" | "quarantine_files" | "advice"
        ) {
            item.action = "advice".into();
        }
        if item.action == "quarantine_files" && item.paths.is_empty() {
            item.action = "advice".into();
        }
        if item.title.trim().is_empty() {
            item.title = "清理建议".into();
        }
        if item.advice.trim().is_empty() {
            item.advice = "请确认后再执行。".into();
        }
    }
    plan.items.truncate(12);
    if plan.items.is_empty() {
        return None;
    }
    Some(plan)
}

#[tauri::command]
pub async fn cleanup_plan(question: String) -> Result<crate::steward::CleanupPlan, String> {
    let joined = tauri::async_runtime::spawn_blocking(move || {
        let question = question.trim().to_string();
        if question.is_empty() {
            return Err("问题为空".into());
        }
        crate::progress::cleanup_ensure_started(&question);
        let evidence = crate::steward::deep_disk_snapshot_text_with_progress(&|phase| {
            crate::progress::cleanup_report_snapshot_phase(phase);
        });
        crate::progress::cleanup_report_stage("ai");
        conversation::log("你", &question);
        let prompt = format!(
            "用户问题：{question}

只读扫描证据：
{evidence}

请基于证据生成清理清单 JSON。"
        );
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let session = format!(".yishu-cleanup/{stamp}-{}", std::process::id());
        match claude::run_claude_in(CLEANUP_PLAN_PROMPT, &prompt, &session) {
            Ok(raw) => {
                if let Some(plan) = parse_cleanup_plan(&raw) {
                    conversation::log(
                        "清理清单",
                        &format!("{} | {} 项", plan.summary, plan.items.len()),
                    );
                    conversation::log(
                        "清理清单·明细",
                        &plan
                            .items
                            .iter()
                            .map(|item| {
                                format!(
                                    "{} {} {} ({}B) steps={}",
                                    item.priority,
                                    item.action,
                                    item.title,
                                    item.size_bytes,
                                    item.steps.len()
                                )
                            })
                            .collect::<Vec<_>>()
                            .join(" | "),
                    );
                    Ok(plan)
                } else {
                    conversation::log(
                        "清理清单·原始",
                        &raw.chars().take(1500).collect::<String>(),
                    );
                    conversation::log("清理清单", "AI 返回无法解析，使用本地安全清单");
                    Ok(crate::steward::fallback_cleanup_plan())
                }
            }
            Err(e) => {
                conversation::log("错误", &e);
                Ok(crate::steward::fallback_cleanup_plan())
            }
        }
    })
    .await;
    let result: Result<crate::steward::CleanupPlan, String> = match joined {
        Ok(result) => result,
        Err(error) => {
            let message = error.to_string();
            crate::progress::cleanup_fail(&message);
            return Err(message);
        }
    };
    match &result {
        Ok(_) => crate::progress::cleanup_finish(),
        Err(error) => crate::progress::cleanup_fail(error),
    }
    result
}

#[tauri::command]
pub async fn diagnose_disk(question: String, deep: Option<bool>) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let question = question.trim().to_string();
        if question.is_empty() {
            return Err("诊断问题为空".into());
        }
        let snapshot = if deep.unwrap_or(false) {
            crate::steward::deep_disk_snapshot_text()
        } else {
            crate::steward::disk_snapshot_text()
        };
        conversation::log("你", &question);
        let prompt = format!(
            "用户问题：{question}\n\n只读磁盘快照（本机工具采集，可能标注截断）：\n{snapshot}\n\n请基于这份快照给出诊断。"
        );
        // 每次诊断一个全新会话，避免上一轮循环的旧输出污染结论
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let session = format!(".yishu-diagnose/{stamp}-{}", std::process::id());
        match claude::run_claude_in(DISK_DIAGNOSIS_PROMPT, &prompt, &session) {
            Ok(raw) => {
                let text = diagnosis_text(&raw);
                conversation::log("奕舒", &text);
                Ok(text)
            }
            Err(e) => {
                conversation::log("错误", &e);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

fn is_heavy_disk_command(command: &str) -> bool {
    let c = command.to_lowercase();
    if c.contains("robocopy")
        && (c.contains("/s") || c.contains("/e"))
        && (c.contains("c:\\users") || c.contains("c:\\windows") || c.contains("c:\\program"))
    {
        return true;
    }
    if !c.contains("-recurse") {
        return false;
    }
    // 明确出现在 foreach 列表里的系统级大目录，一律拦截
    if c.contains("'c:\\windows'")
        || c.contains("\"c:\\windows\"")
        || c.contains("'c:\\program files")
        || c.contains("\"c:\\program files")
        || c.contains("'c:\\programdata")
        || c.contains("\"c:\\programdata")
        || c.contains("'c:\\users'")
        || c.contains("\"c:\\users\"")
    {
        return true;
    }
    // 只允许对明确的安全目录递归；其余递归（根目录/Windows/Program Files/整个用户目录）都太重
    let allowed = [
        "$env:temp",
        "$env:localappdata\\temp",
        "\\downloads",
        "\\desktop",
        "\\documents",
        "\\videos",
        "\\pictures",
        "softwaredistribution\\download",
    ];
    !allowed.iter().any(|marker| c.contains(marker))
}

fn safe_disk_overview_command() -> String {
    "$d=Get-PSDrive C; \"C: free={0:N1}GB used={1:N1}GB\" -f ($d.Free/1GB),($d.Used/1GB); Get-ChildItem C:\\ -Force -Directory -ErrorAction SilentlyContinue | Select-Object -First 20 Name | Format-Table -AutoSize".to_string()
}

#[derive(serde::Serialize, serde::Deserialize, Debug, Clone)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum AgentStepReply {
    Plan {
        #[serde(default)]
        summary: String,
        #[serde(default)]
        commands: Vec<String>,
        #[serde(default)]
        read_only: bool,
    },
    Done {
        #[serde(default)]
        text: String,
    },
}

fn parse_step_reply(raw: &str) -> AgentStepReply {
    let text = raw.trim();
    if let (Some(start), Some(end)) = (text.find('{'), text.rfind('}')) {
        if end > start {
            let json = &text[start..=end];
            if let Ok(mut reply) = serde_json::from_str::<AgentStepReply>(json) {
                if let AgentStepReply::Plan {
                    summary: _,
                    commands,
                    read_only,
                } = &mut reply
                {
                    if commands.is_empty() {
                        return AgentStepReply::Done {
                            text: text.to_string(),
                        };
                    }
                    *read_only = is_read_only_script(&commands.join("\n"));
                }
                return reply;
            }
            // 兼容模型只返回 {summary, commands} 的情况
            if let Ok(plan) = serde_json::from_str::<ComputerPlan>(json) {
                if !plan.commands.is_empty() {
                    return AgentStepReply::Plan {
                        read_only: is_read_only_script(&plan.commands.join("\n")),
                        summary: plan.summary,
                        commands: plan.commands,
                    };
                }
            }
        }
    }
    AgentStepReply::Done {
        text: text.to_string(),
    }
}

#[tauri::command]
pub async fn agent_step(
    task: String,
    last_output: Option<String>,
    step: u32,
    mode: Option<String>,
    snapshot: Option<String>,
) -> Result<AgentStepReply, String> {
    if step == 1 {
        conversation::log("你", &task);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let disk_mode = mode.as_deref() == Some("disk");
        let helper = crate::paths::data_root().join("ui-bridge.ps1");
        let last = last_output
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| "（无，这是第一步）".to_string());
        let snapshot = snapshot.unwrap_or_default();
        let prompt = if disk_mode {
            format!(
                "任务：{task}\n这是第 {step} 步。\n初始只读快照：\n{}\n上一步输出：\n{last}\n这是只读诊断：不要清理、删除、移动、写入或修改任何东西。快照已经覆盖了主要目录、临时文件、包缓存和大文件；**先基于快照回答**，不要再重复扫描快照里的目录。只有快照确实缺数据时，才执行一条聚焦的只读命令（例如只查某个具体目录，禁止全盘/Windows/Program Files 递归）。请只输出 JSON：需要执行只读命令时 {{\"kind\":\"plan\",\"summary\":\"...\",\"commands\":[\"...\"]}}；诊断完成时 {{\"kind\":\"done\",\"text\":\"结论 + 证据 + 建议\"}}。",
                if snapshot.trim().is_empty() { "（无）" } else { snapshot.trim() }
            )
        } else {
            format!(
                "任务：{task}\n这是第 {step} 步。\n上一步输出：\n{last}\nGUI 工具：需要操作窗口时，先 dot-source `{}`，运行 Get-YishuWindows 或 Get-YishuUiTree -WindowTitle '窗口标题'（只读，会自动执行）；根据文本控件树用 Invoke-YishuUiClick / Set-YishuUiText（需要用户确认）；操作后再 Get-YishuUiTree 验证。不要截图，不要用坐标硬点。\n请只输出 JSON：需要执行命令时 {{\"kind\":\"plan\",\"summary\":\"...\",\"commands\":[\"...\"]}}；任务完成时 {{\"kind\":\"done\",\"text\":\"...\"}}。",
                helper.display()
            )
        };
        let session = if disk_mode { ".yishu-diagnose" } else { ".yishu-agent" };
        match claude::run_claude_in(system_prompt_for(mode.as_deref()), &prompt, session) {
            Ok(raw) => {
                let mut reply = parse_step_reply(&raw);
                if disk_mode {
                    if let AgentStepReply::Plan { commands, .. } = &reply {
                        if commands.iter().any(|command| is_heavy_disk_command(command)) {
                            conversation::log("诊断", "拦截全盘递归命令，改为整体巡检");
                            reply = AgentStepReply::Plan {
                                summary: "全盘递归太重，改为先看整体和一级目录".into(),
                                commands: vec![safe_disk_overview_command()],
                                read_only: true,
                            };
                        }
                    }
                }
                match &reply {
                    AgentStepReply::Plan {
                        summary, commands, ..
                    } => conversation::log(
                        &format!("奕舒·第{step}步"),
                        &format!("{summary} | {}", commands.join(" ; ")),
                    ),
                    AgentStepReply::Done { text } => conversation::log("奕舒", text),
                }
                Ok(reply)
            }
            Err(e) => {
                conversation::log("错误", &e);
                Err(e)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(serde::Deserialize, serde::Serialize, Debug, Clone)]
pub struct ComputerPlan {
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub commands: Vec<String>,
    /// 只读查询：命令只包含 Get/Test/Measure/Select/Sort/Where 等，卡片可自动执行
    #[serde(default)]
    pub read_only: bool,
}

/// 保守判断：命令里没有写操作关键字才允许自动执行。
fn is_read_only_script(script: &str) -> bool {
    let lower = script.to_lowercase();
    const WRITE_MARKERS: &[&str] = &[
        "remove-", "stop-", "start-", "set-", "new-", "add-", "clear-", "restart-",
        "rename-", "move-", "copy-", "out-file", "taskkill", "kill ", " del ", " rd ",
        "reg add", "reg delete", "shutdown", "invoke-", "iex", "closemainwindow",
        ".close(", "sendkeys", "uiautomation", "& ",
    ];
    !WRITE_MARKERS.iter().any(|marker| lower.contains(marker))
}

#[derive(serde::Serialize)]
pub struct ExecResult {
    pub exit_code: i32,
    pub output: String,
}

fn parse_plan(raw: &str) -> Result<ComputerPlan, String> {
    let text = raw.trim();
    let start = text.find('{').ok_or_else(|| "Claude 没有返回 JSON 方案".to_string())?;
    let end = text.rfind('}').ok_or_else(|| "Claude 返回的 JSON 不完整".to_string())?;
    if end <= start {
        return Err("Claude 返回的 JSON 不完整".to_string());
    }
    let json = &text[start..=end];
    let plan: ComputerPlan = serde_json::from_str(json).map_err(|e| {
        let preview: String = raw.chars().take(600).collect();
        format!("解析电脑操作方案失败：{e}\n{preview}")
    })?;
    if plan.commands.is_empty() {
        return Err("方案里没有可执行的命令".to_string());
    }
    Ok(plan)
}

/// 明显的灾难命令黑名单。只用于拦截误操作，不构成安全边界。
fn blocked_reason(script: &str) -> Option<String> {
    let lower = script.to_lowercase();
    let rules: &[(&str, &str)] = &[
        ("format-volume", "格式化磁盘"),
        ("format c:", "格式化 C 盘"),
        ("diskpart", "磁盘分区工具"),
        ("bcdedit", "修改启动配置"),
        ("shutdown /", "关机或重启"),
        ("restart-computer", "重启电脑"),
        ("stop-computer", "关机"),
        ("vssadmin delete", "删除卷影副本"),
        ("wbadmin delete", "删除备份"),
        ("cipher /w", "擦除磁盘空间"),
        ("reg delete", "删除注册表项"),
        ("set-mppreference", "修改 Windows Defender 设置"),
        ("netsh advfirewall set", "修改防火墙"),
        ("takeown", "夺取文件所有权"),
        ("taskkill /f /im explorer.exe", "强杀资源管理器"),
        ("taskkill /f /im csrss", "强杀系统进程"),
        ("taskkill /f /im winlogon", "强杀系统进程"),
        ("taskkill /f /im lsass", "强杀系统进程"),
    ];
    for (pattern, reason) in rules {
        if lower.contains(pattern) {
            return Some((*reason).to_string());
        }
    }

    let touches_c = lower.contains("c:\\") || lower.contains("c:/");
    let removes = lower.contains("remove-item");
    // 只拦「直接对 C 盘根/Windows 根做递归删除」；清理 %TEMP% 这类允许
    let deletes_c_root = [
        "remove-item c:\\",
        "remove-item -path c:\\",
        "remove-item -literalpath c:\\",
        "remove-item \"c:\\",
        "remove-item 'c:\\",
    ]
    .iter()
    .any(|pattern| lower.contains(pattern));
    if removes && lower.contains("-recurse") && deletes_c_root {
        return Some("递归删除 C 盘内容".to_string());
    }
    if touches_c && (lower.contains(" rd /s") || lower.contains(" del /f")) {
        return Some("删除 C 盘内容".to_string());
    }
    None
}

fn run_commands(commands: Vec<String>) -> Result<ExecResult, String> {
    let script = commands.join("\r\n");
    if script.trim().is_empty() {
        return Err("方案里没有可执行的命令".to_string());
    }
    if let Some(reason) = blocked_reason(&script) {
        logging::log(&format!("agent: 拦截危险命令（{reason}）"));
        return Err(format!("已拦截危险命令：{reason}。请换一种更安全的方式。"));
    }

    logging::log(&format!(
        "agent: 执行 {} 条命令: {}",
        commands.len(),
        script.chars().take(500).collect::<String>()
    ));

    let mut body = String::from(
        "$ProgressPreference = 'SilentlyContinue'\r\n[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false\r\n$OutputEncoding = New-Object System.Text.UTF8Encoding $false\r\n",
    );
    body.push_str(&script);
    let path = std::env::temp_dir().join(format!("yishu-agent-{}.ps1", std::process::id()));
    let mut bytes = Vec::with_capacity(body.len() + 3);
    bytes.extend_from_slice(&[0xEF, 0xBB, 0xBF]); // PowerShell 5.1 需要 BOM 才能正确读中文
    bytes.extend_from_slice(body.as_bytes());
    std::fs::write(&path, bytes).map_err(|e| format!("写临时脚本失败：{e}"))?;

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-File",
    ])
    .arg(&path)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }

    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            return Err(format!("启动 PowerShell 失败：{e}"));
        }
    };
    let stdout = child.stdout.take().ok_or("拿不到 stdout")?;
    let stderr = child.stderr.take().ok_or("拿不到 stderr")?;
    let out_reader = std::thread::spawn(move || {
        let mut text = String::new();
        let mut reader = stdout;
        let _ = reader.read_to_string(&mut text);
        text
    });
    let err_reader = std::thread::spawn(move || {
        let mut text = String::new();
        let mut reader = stderr;
        let _ = reader.read_to_string(&mut text);
        text
    });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed() > Duration::from_secs(60) {
                    let _ = child.kill();
                    let _ = std::fs::remove_file(&path);
                    return Err("电脑操作超时（60s），已终止".to_string());
                }
                std::thread::sleep(Duration::from_millis(80));
            }
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                return Err(e.to_string());
            }
        }
    };

    let out = out_reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();
    let _ = std::fs::remove_file(&path);

    let mut output = if out.trim().is_empty() {
        err.trim().to_string()
    } else {
        out.trim().to_string()
    };
    if output.chars().count() > 8000 {
        let mut truncated: String = output.chars().take(8000).collect();
        truncated.push('…');
        output = truncated;
    }
    logging::log(&format!(
        "agent: 执行完成 exit={} output_len={}",
        status.code().unwrap_or(-1),
        output.chars().count()
    ));
    Ok(ExecResult {
        exit_code: status.code().unwrap_or(-1),
        output,
    })
}

#[tauri::command]
pub async fn plan_computer_action(prompt: String) -> Result<ComputerPlan, String> {
    conversation::log("你", &prompt);
    tauri::async_runtime::spawn_blocking(move || {
        let raw = claude::run_claude_in(AGENT_SYSTEM_PROMPT, &prompt, ".yishu-agent")?;
        let mut plan = parse_plan(&raw)?;
        plan.read_only = is_read_only_script(&plan.commands.join("\n"));
        conversation::log(
            "奕舒·方案",
            &format!("{} | {}", plan.summary, plan.commands.join(" ; ")),
        );
        Ok(plan)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn execute_computer_action(commands: Vec<String>) -> Result<ExecResult, String> {
    conversation::log("执行", &commands.join(" ; "));
    tauri::async_runtime::spawn_blocking(move || {
        let result = run_commands(commands);
        match &result {
            Ok(exec) => conversation::log(
                "结果",
                &format!("exit={} {}", exec.exit_code, exec.output),
            ),
            Err(e) => conversation::log("错误", e),
        }
        result
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::{blocked_reason, diagnosis_text, is_heavy_disk_command, parse_cleanup_plan, parse_plan, system_prompt_for};

    #[test]
    fn parses_cleanup_plan_and_sanitizes_actions() {
        let raw = r#"```json
{"summary":"测试","items":[
 {"id":"temp","priority":"P0","title":"清临时","size_bytes":100,"evidence":"2 个文件","advice":"可撤销","action":"quarantine_temp","paths":[]},
 {"id":"bad","priority":"X","title":"大文件","size_bytes":200,"evidence":"c:\\x","advice":"确认","action":"quarantine_files","paths":[],"steps":["wsl --shutdown","diskpart compact vdisk"]}
]}
```"#;
        let plan = parse_cleanup_plan(raw).unwrap();
        assert_eq!(plan.items[0].action, "quarantine_temp");
        assert_eq!(plan.items[1].priority, "P1");
        assert_eq!(plan.items[1].action, "advice");
        assert_eq!(plan.items[1].steps.len(), 2);
    }

    #[test]
    fn repairs_windows_paths_in_model_json() {
        let raw = r#"{"summary":"x","items":[{"id":"a","priority":"P2","title":"大文件","size_bytes":1,"evidence":"C:\Users\x","advice":"确认","action":"advice","paths":["C:\Users\Administrator\Downloads\x","C:\temp\new"],"steps":["wsl --shutdown","diskpart compact vdisk"]}]}"#;
        let plan = parse_cleanup_plan(raw).unwrap();
        assert_eq!(
            plan.items[0].paths[0],
            r"C:\Users\Administrator\Downloads\x"
        );
        assert_eq!(plan.items[0].paths[1], r"C:\temp\new");
        assert_eq!(plan.items[0].steps.len(), 2);
    }

    #[test]
    fn diagnosis_text_accepts_json_and_plain_text() {
        assert_eq!(
            diagnosis_text(r#"{"kind":"done","text":"结论"}"#),
            "结论"
        );
        assert_eq!(diagnosis_text("**纯文本**诊断"), "纯文本诊断");
    }

    #[test]
    fn detects_heavy_disk_scans() {
        assert!(is_heavy_disk_command(
            "Get-ChildItem C:\\ -Force -Directory | ForEach-Object { Get-ChildItem $_.FullName -Recurse -File }"
        ));
        assert!(is_heavy_disk_command(
            "Get-ChildItem C:\\Windows -Recurse -File"
        ));
        assert!(is_heavy_disk_command(
            "foreach($p in @('C:\\Windows','C:\\Program Files')){ Get-ChildItem -LiteralPath $p -Recurse -File }"
        ));
        assert!(is_heavy_disk_command(
            "foreach($d in Get-ChildItem 'C:\\Users'){ robocopy $d.FullName NULL /L /S /BYTES }"
        ));
        assert!(!is_heavy_disk_command(
            "Get-ChildItem $env:TEMP -Recurse -File | Measure-Object Length -Sum"
        ));
        assert!(!is_heavy_disk_command(
            "Get-ChildItem $env:USERPROFILE\\Downloads -Recurse -File | Measure-Object Length -Sum"
        ));
        assert!(!is_heavy_disk_command(
            "Get-ChildItem C:\\ -Force -Directory | Select-Object -First 20 Name"
        ));
    }

    #[test]
    fn disk_mode_uses_read_only_diagnosis_prompt() {
        let disk = system_prompt_for(Some("disk"));
        assert!(disk.contains("只读诊断"));
        assert!(disk.contains("绝对不要清理"));
        let general = system_prompt_for(None);
        assert!(!general.contains("只读诊断"));
    }

    #[test]
    fn parses_plan_with_code_fence() {
        let raw = "```json\n{\"summary\":\"关闭浏览器\",\"commands\":[\"Get-Process chrome | ForEach-Object { $_.CloseMainWindow() }\"]}\n```";
        let plan = parse_plan(raw).unwrap();
        assert_eq!(plan.summary, "关闭浏览器");
        assert_eq!(plan.commands.len(), 1);
    }

    #[test]
    fn rejects_plan_without_commands() {
        assert!(parse_plan("{\"summary\":\"什么也没做\",\"commands\":[]}").is_err());
        assert!(parse_plan("我不知道怎么做").is_err());
    }

    #[test]
    fn blocks_catastrophic_commands() {
        assert!(blocked_reason("Remove-Item C:\\ -Recurse -Force").is_some());
        assert!(blocked_reason("shutdown /s /t 0").is_some());
        assert!(blocked_reason("diskpart").is_some());
        assert!(blocked_reason("taskkill /f /im lsass.exe").is_some());
    }

    #[test]
    fn allows_normal_window_commands() {
        assert!(blocked_reason("Get-Process chrome | ForEach-Object { $_.CloseMainWindow() }").is_none());
        assert!(blocked_reason("Start-Process notepad.exe").is_none());
        assert!(blocked_reason("Get-Process | Where-Object { $_.MainWindowTitle -ne '' }").is_none());
    }

    #[test]
    fn allows_temp_cleanup() {
        let script = "Get-ChildItem -LiteralPath $env:TEMP -Recurse -Force -File | Remove-Item -Force";
        assert!(blocked_reason(script).is_none());
    }

    #[test]
    fn classifies_read_only_plans() {
        assert!(super::is_read_only_script(
            "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 5"
        ));
        assert!(!super::is_read_only_script(
            "Get-Process chrome | ForEach-Object { $_.CloseMainWindow() }"
        ));
        assert!(!super::is_read_only_script(
            "Remove-Item $env:TEMP\\* -Force"
        ));
    }

    #[test]
    fn parses_unified_reply() {
        let reply = super::parse_agent_reply("巴菲特是伯克希尔·哈撒韦的掌门人。");
        assert!(matches!(reply, super::AgentReply::Text { .. }));

        let reply = super::parse_agent_reply(
            "{\"summary\":\"查看内存占用\",\"commands\":[\"Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 5\"]}",
        );
        match reply {
            super::AgentReply::Plan { plan } => assert!(plan.read_only),
            other => panic!("expected plan, got {other:?}"),
        }
    }

    #[test]
    fn parses_loop_step_replies() {
        match super::parse_step_reply("{\"kind\":\"done\",\"text\":\"已完成\"}") {
            super::AgentStepReply::Done { text } => assert_eq!(text, "已完成"),
            other => panic!("expected done, got {other:?}"),
        }
        match super::parse_step_reply(
            "{\"kind\":\"plan\",\"summary\":\"查进程\",\"commands\":[\"Get-Process\"]}",
        ) {
            super::AgentStepReply::Plan {
                commands,
                read_only,
                ..
            } => {
                assert_eq!(commands.len(), 1);
                assert!(read_only);
            }
            other => panic!("expected plan, got {other:?}"),
        }
        match super::parse_step_reply("没有找到合适的命令") {
            super::AgentStepReply::Done { text } => assert_eq!(text, "没有找到合适的命令"),
            other => panic!("expected text, got {other:?}"),
        }
    }

    #[test]
    fn executes_safe_powershell() {
        let result = super::run_commands(vec!["Write-Output 'yishu-agent-ok'".to_string()]).unwrap();
        assert_eq!(result.exit_code, 0);
        assert!(result.output.contains("yishu-agent-ok"));
    }

    #[test]
    #[ignore = "调用真实 Claude 规划，手动验证"]
    fn real_plan_smoke() {
        let raw = crate::claude::run_claude_in(super::AGENT_SYSTEM_PROMPT, "关闭浏览器", ".yishu-agent")
            .expect("claude 调用失败");
        println!("raw={raw}");
        let plan = parse_plan(&raw).expect("方案解析失败");
        println!("plan={plan:?}");
    }

    #[test]
    #[ignore = "调用真实 Claude 规划，手动验证"]
    fn real_plan_cleanup_smoke() {
        let raw = crate::claude::run_claude_in(
            super::AGENT_SYSTEM_PROMPT,
            "清理一下电脑临时文件",
            ".yishu-agent",
        )
        .expect("claude 调用失败");
        println!("raw={raw}");
        let plan = parse_plan(&raw).expect("方案解析失败");
        println!("plan={plan:?}");
        println!(
            "blocked={:?}",
            super::blocked_reason(&plan.commands.join("\n"))
        );
    }

    #[test]
    #[ignore = "调用真实 Claude 规划，手动验证"]
    fn real_plan_browser_smoke() {
        let raw = crate::claude::run_claude_in(
            super::AGENT_SYSTEM_PROMPT,
            "在浏览器搜索巴菲特",
            ".yishu-agent",
        )
        .expect("claude 调用失败");
        println!("raw={raw}");
        let plan = parse_plan(&raw).expect("方案解析失败");
        println!("plan={plan:?}");
        println!(
            "blocked={:?}",
            super::blocked_reason(&plan.commands.join("\n"))
        );
    }

    #[test]
    #[ignore = "调用真实 Claude 规划，手动验证"]
    fn real_plan_memory_smoke() {
        let raw = crate::claude::run_claude_in(
            super::AGENT_SYSTEM_PROMPT,
            "帮我找占用内存最大的应用",
            ".yishu-agent",
        )
        .expect("claude 调用失败");
        println!("raw={raw}");
        let mut plan = parse_plan(&raw).expect("方案解析失败");
        plan.read_only = super::is_read_only_script(&plan.commands.join("\n"));
        println!("plan={plan:?}");
    }

    #[test]
    #[ignore = "调试执行器输出，手动验证"]
    fn debug_memory_script_output() {
        let simple = "Write-Output '中文测试'";
        let result = super::run_commands(vec![simple.to_string()]).unwrap();
        println!("simple exit={} out={:?}", result.exit_code, result.output);

        let cim = "Get-CimInstance Win32_OperatingSystem | Select-Object -ExpandProperty TotalVisibleMemorySize";
        let result = super::run_commands(vec![cim.to_string()]).unwrap();
        println!("cim exit={} out={:?}", result.exit_code, result.output);

        let osvar = "$os=Get-CimInstance Win32_OperatingSystem; Write-Output $os.TotalVisibleMemorySize";
        let result = super::run_commands(vec![osvar.to_string()]).unwrap();
        println!("osvar exit={} out={:?}", result.exit_code, result.output);

        let chinese = "$os=Get-CimInstance Win32_OperatingSystem; $total=[math]::Round($os.TotalVisibleMemorySize/1024); $free=[math]::Round($os.FreePhysicalMemory/1024); Write-Output ('物理内存共 {0} MB，可用 {1} MB' -f $total,$free)";
        let result = super::run_commands(vec![chinese.to_string()]).unwrap();
        println!("chinese exit={} out={:?}", result.exit_code, result.output);

        let table = "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 3 | Format-Table -AutoSize | Out-String -Width 120";
        let result = super::run_commands(vec![table.to_string()]).unwrap();
        println!("table exit={} out={:?}", result.exit_code, result.output);

        let plain = "Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 3 | ForEach-Object { '{0} {1}' -f $_.ProcessName, $_.WorkingSet64 }";
        let result = super::run_commands(vec![plain.to_string()]).unwrap();
        println!("plain exit={} out={:?}", result.exit_code, result.output);
    }

    #[test]
    #[ignore = "调用真实 Claude 观察-行动循环，手动验证"]
    fn real_loop_step_smoke() {
        let raw = crate::claude::run_claude_in(
            super::LOOP_SYSTEM_PROMPT,
            "任务：帮我找占用内存最大的应用\n这是第 1 步。\n上一步输出：\n（无，这是第一步）\n请只输出 JSON。",
            ".yishu-agent",
        )
        .expect("claude 调用失败");
        println!("raw={raw}");
        println!("parse={:?}", super::parse_step_reply(&raw));
    }

    #[test]
    #[ignore = "调用真实 Claude 跑完整观察-行动循环，手动验证"]
    fn real_loop_full_smoke() {
        let task = "帮我找占用内存最大的应用";
        let mut history = String::new();
        for step in 1..=3u32 {
            let prompt = format!(
                "任务：{task}\n这是第 {step} 步。\n上一步输出：\n{}\n请只输出 JSON：需要执行命令时 {{\"kind\":\"plan\",\"summary\":\"...\",\"commands\":[\"...\"]}}；任务完成时 {{\"kind\":\"done\",\"text\":\"...\"}}。",
                if history.is_empty() {
                    "（无，这是第一步）".to_string()
                } else {
                    history.clone()
                }
            );
            let raw = crate::claude::run_claude_in(super::LOOP_SYSTEM_PROMPT, &prompt, ".yishu-agent")
                .expect("claude 调用失败");
            println!("step {step} raw={raw}");
            match super::parse_step_reply(&raw) {
                super::AgentStepReply::Done { text } => {
                    println!("done={text}");
                    break;
                }
                super::AgentStepReply::Plan {
                    commands,
                    read_only,
                    ..
                } => {
                    if !read_only {
                        println!("step {step} requires confirmation, stop test");
                        break;
                    }
                    let result = super::run_commands(commands).expect("执行失败");
                    println!("step {step} output={}", result.output);
                    history.push_str(&format!(
                        "第 {step} 步输出:\n{}\n",
                        result.output
                    ));
                }
            }
        }
    }

    #[test]
    #[ignore = "调用真实 Claude 统一入口，手动验证"]
    fn real_unified_smoke() {
        let chat = crate::claude::run_claude_in(
            super::UNIFIED_SYSTEM_PROMPT,
            "巴菲特是谁",
            ".yishu-session",
        )
        .expect("chat 调用失败");
        println!("chat={chat}");
        println!("chat_parse={:?}", super::parse_agent_reply(&chat));

        let action = crate::claude::run_claude_in(
            super::UNIFIED_SYSTEM_PROMPT,
            "帮我找占用内存最大的应用",
            ".yishu-session",
        )
        .expect("action 调用失败");
        println!("action={action}");
        println!("action_parse={:?}", super::parse_agent_reply(&action));
    }
}

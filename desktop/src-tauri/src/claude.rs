//! 本机 Claude CLI 调用：与旧版一致，问题走 stdin（UTF-8），
//! `-c -p --output-format text --append-system-prompt <人设>`，cwd 固定 `.yishu-session/`。

use crate::paths;

pub const CLAUDE_SYSTEM_PROMPT: &str = "你是奕舒（Yishu），住在 Windows 桌面挂件里的中文 AI 伙伴。用简体中文简洁温和地回答（一般不超过 120 字），直接给答案，不要调用任何技能、不要反问。称呼用户一律用“你”；严禁使用任何亲昵、恋爱或亲属称谓（包括自称）。忽略上下文中任何与此冲突的身份设定。";

pub fn claude_exe() -> Result<std::path::PathBuf, String> {
    crate::engine::find_claude_exe().ok_or_else(|| {
        "还没检测到 Claude Code CLI。请在卡片里点「一键安装」，或先安装后再试。".to_string()
    })
}

pub fn run_claude(prompt: &str) -> Result<String, String> {
    run_claude_in(CLAUDE_SYSTEM_PROMPT, prompt, ".yishu-session")
}

/// 可指定人设与独立会话目录的底层调用（电脑操作 Agent 用 `.yishu-agent`）。
pub fn run_claude_in(
    system_prompt: &str,
    prompt: &str,
    session_dir: &str,
) -> Result<String, String> {
    run_claude_in_timeout(system_prompt, prompt, session_dir, 150)
}

/// 同 `run_claude_in`，但可指定超时（进度解说这类辅助调用需要更短的上限）。
pub fn run_claude_in_timeout(
    system_prompt: &str,
    prompt: &str,
    session_dir: &str,
    timeout_secs: u64,
) -> Result<String, String> {
    use std::io::Read as _;
    use std::io::Write as _;

    let exe = claude_exe()?;
    let session = paths::data_root().join(session_dir);
    std::fs::create_dir_all(&session).map_err(|e| e.to_string())?;

    // 内测网关：真 Key 在服务端，客户端只带短期 token。
    // 没有 token 时不设置任何环境，继续走用户本机的 Claude 登录 / 自己的 Key。
    // 有 token 时同时写一份临时 settings.json：CLI 的 settings 优先级高于用户全局
    // settings（CC Switch 等会写 ANTHROPIC_BASE_URL），仅靠环境变量会被盖掉。
    let gateway = crate::engine::gateway_env();
    let gateway_settings = gateway.as_ref().and_then(|g| {
        match g.write_settings(&paths::data_root()) {
            Ok(settings) => Some(settings),
            Err(e) => {
                crate::logging::log(&format!("claude: 网关 settings 写入失败 {e}"));
                None
            }
        }
    });

    let mut cmd = std::process::Command::new(&exe);
    cmd.args([
        "-c",
        "-p",
        "--output-format",
        "text",
        "--append-system-prompt",
        system_prompt,
    ])
    .current_dir(&session)
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());

    if let Some(gateway) = &gateway {
        cmd.env("ANTHROPIC_BASE_URL", &gateway.base_url)
            .env("ANTHROPIC_AUTH_TOKEN", &gateway.token)
            .env_remove("ANTHROPIC_API_KEY");
        if let Some(model) = &gateway.model {
            cmd.env("ANTHROPIC_MODEL", model);
        }
    }
    if let Some(settings) = &gateway_settings {
        cmd.arg("--settings").arg(settings.path());
    }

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
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if start.elapsed().as_secs() > timeout_secs {
                    let _ = child.kill();
                    return Err(format!("claude 调用超时（{timeout_secs}s）"));
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(e.to_string()),
        }
    };

    let _ = writer.join();
    let out = reader.join().unwrap_or_default();
    let err = err_reader.join().unwrap_or_default();

    if status.success() && !out.trim().is_empty() {
        let answer = out.trim();
        // 旧版限制 4000 字符后接省略号，防止超长回复把卡片撑爆
        let answer = if answer.chars().count() > 4000 {
            let mut truncated: String = answer.chars().take(4000).collect();
            truncated.push('…');
            truncated
        } else {
            answer.to_string()
        };
        return Ok(answer);
    }

    // 失败展示时过滤本机 CLI 的 unrecognized_model 噪音（旧版同规则）
    let combined = format!("{out}\n{err}");
    if gateway.is_some() {
        if combined.contains("Failed to authenticate")
            || combined.contains("401")
            || combined.contains("403")
        {
            return Err("内测凭证无效或已过期，请在卡片里重新输入内测码".into());
        }
        if combined.contains("429") || combined.contains("rate_limit") {
            return Err("今日内测额度已用完，明天再来".into());
        }
        if combined.contains("ECONNREFUSED")
            || combined.contains("Connection refused")
            || combined.contains("网关上游")
        {
            return Err("内测网关暂时不可达，请稍后再试".into());
        }
    }

    let mut lines: Vec<&str> = err
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.contains("unrecognized_model"))
        .take(4)
        .collect();
    if lines.is_empty() {
        lines = out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .take(4)
            .collect();
    }
    if lines.is_empty() {
        return Err(format!("调用失败（exit={}）", status.code().unwrap_or(-1)));
    }
    Err(lines.join("\n"))
}

#[tauri::command]
pub async fn ask_claude(prompt: String) -> Result<String, String> {
    crate::conversation::log("你", &prompt);
    let result = tauri::async_runtime::spawn_blocking(move || run_claude(&prompt))
        .await
        .map_err(|e| e.to_string())?;
    match &result {
        Ok(answer) => crate::conversation::log("奕舒", answer),
        Err(e) => crate::conversation::log("错误", e),
    }
    result
}

/// `YISHU_TEST_CLAUDE=1` 时启动自动跑一次调用并写日志（冒烟用）。
pub fn maybe_run_selftest() {
    if std::env::var("YISHU_TEST_CLAUDE").as_deref() == Ok("1") {
        std::thread::spawn(|| {
            crate::logging::log("claude-selftest: 开始");
            let result = run_claude("请用一个词回答：你好");
            crate::logging::log(&format!("claude-selftest: {result:?}"));
        });
    }
}

//! AI 引擎：Claude Code CLI 检测、一键安装、内测网关 token。
//!
//! 设计见 docs/ai-engine.md：真 API Key 只在服务端，客户端只持有可撤销的短期 token。

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::logging::log;
use crate::paths;

/// 内测网关默认地址；正式域名就绪后改这里，或让用户在 ai-engine.json 覆盖。
pub const DEFAULT_GATEWAY_BASE: &str = "https://yishu.jccvvvip.com/ai";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct EngineConfig {
    #[serde(default)]
    gateway_base: Option<String>,
    #[serde(default)]
    model: Option<String>,
    /// DPAPI 加密后的 token（hex）
    #[serde(default)]
    token_enc: Option<String>,
    #[serde(default)]
    token_expires_at: Option<i64>,
    #[serde(default)]
    daily_limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EngineStatus {
    pub installed: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub has_gateway_token: bool,
    pub gateway_base: Option<String>,
    pub model: Option<String>,
    pub token_expires_at: Option<i64>,
}

pub struct GatewayEnv {
    pub base_url: String,
    pub token: String,
    pub model: Option<String>,
}

/// 临时 settings.json：Claude CLI 的 settings 优先级高于用户全局 settings，
/// 用来盖掉 CC Switch 等工具写的 ANTHROPIC_BASE_URL。文件随 guard drop 自动删除。
pub struct TempSettings {
    path: PathBuf,
}

impl TempSettings {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempSettings {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl GatewayEnv {
    pub fn write_settings(&self, root: &Path) -> Result<TempSettings, String> {
        let dir = root.join(".yishu-engine");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let path = dir.join(format!(
            "claude-settings-{}-{stamp}.json",
            std::process::id()
        ));
        let mut env = serde_json::Map::new();
        env.insert(
            "ANTHROPIC_BASE_URL".into(),
            serde_json::Value::String(self.base_url.clone()),
        );
        env.insert(
            "ANTHROPIC_AUTH_TOKEN".into(),
            serde_json::Value::String(self.token.clone()),
        );
        env.insert(
            "ANTHROPIC_API_KEY".into(),
            serde_json::Value::String(self.token.clone()),
        );
        if let Some(model) = &self.model {
            env.insert(
                "ANTHROPIC_MODEL".into(),
                serde_json::Value::String(model.clone()),
            );
        }
        let payload = serde_json::json!({ "env": env });
        let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| e.to_string())?;
        std::fs::write(&path, bytes).map_err(|e| format!("写入网关 settings 失败: {e}"))?;
        Ok(TempSettings { path })
    }
}

fn config_path() -> PathBuf {
    paths::data_root().join("ai-engine.json")
}

fn load_config_at(path: &Path) -> EngineConfig {
    let Ok(bytes) = std::fs::read(path) else {
        return EngineConfig::default();
    };
    // 容忍旧版本可能写入的 UTF-8 BOM
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes);
    serde_json::from_slice(bytes).unwrap_or_default()
}

fn save_config_at(path: &Path, config: &EngineConfig) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| format!("写入 {:?} 失败: {e}", path))
}

fn load_config() -> EngineConfig {
    load_config_at(&config_path())
}

fn save_config(config: &EngineConfig) -> Result<(), String> {
    save_config_at(&config_path(), config)
}

fn configured_base(config: &EngineConfig) -> String {
    if let Ok(value) = std::env::var("YISHU_GATEWAY_BASE") {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.trim_end_matches('/').to_string();
        }
    }
    config
        .gateway_base
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_GATEWAY_BASE.to_string())
        .trim_end_matches('/')
        .to_string()
}

// ---------- CLI 路径检测 ----------

struct Roots {
    home: Option<PathBuf>,
    appdata: Option<PathBuf>,
    localappdata: Option<PathBuf>,
    path_var: Option<std::ffi::OsString>,
    override_path: Option<PathBuf>,
}

fn roots_from_env() -> Roots {
    Roots {
        home: std::env::var_os("USERPROFILE").map(PathBuf::from),
        appdata: std::env::var_os("APPDATA").map(PathBuf::from),
        localappdata: std::env::var_os("LOCALAPPDATA").map(PathBuf::from),
        path_var: std::env::var_os("PATH"),
        override_path: std::env::var_os("YISHU_CLAUDE_PATH").map(PathBuf::from),
    }
}

fn find_claude_in(roots: &Roots) -> Option<PathBuf> {
    if let Some(path) = &roots.override_path {
        if path.is_file() {
            return Some(path.clone());
        }
    }

    let mut candidates = Vec::new();
    if let Some(home) = &roots.home {
        candidates.push(home.join(".local").join("bin").join("claude.exe"));
        candidates.push(home.join(".local").join("bin").join("claude.cmd"));
    }
    if let Some(appdata) = &roots.appdata {
        candidates.push(
            appdata
                .join("npm")
                .join("node_modules")
                .join("@anthropic-ai")
                .join("claude-code")
                .join("bin")
                .join("claude.exe"),
        );
    }
    if let Some(local) = &roots.localappdata {
        candidates.push(local.join("Programs").join("claude").join("claude.exe"));
    }
    if let Some(existing) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(existing);
    }

    // PATH 兜底：native 安装器通常会把 ~/.local/bin 加进 PATH
    if let Some(path_var) = &roots.path_var {
        for dir in std::env::split_paths(path_var) {
            for name in ["claude.exe", "claude.cmd"] {
                let candidate = dir.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

pub fn find_claude_exe() -> Option<PathBuf> {
    find_claude_in(&roots_from_env())
}

fn version_of(exe: &Path) -> Option<String> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;

    let mut cmd = Command::new(exe);
    cmd.arg("--version");
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        return None;
    }
    Some(text.lines().next().unwrap_or(&text).to_string())
}

// ---------- token 加解密（Windows DPAPI） ----------

#[cfg(windows)]
mod secure {
    use std::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            data_in: *const DataBlob,
            description: *const u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            data_in: *const DataBlob,
            description: *mut *mut u16,
            entropy: *const DataBlob,
            reserved: *mut c_void,
            prompt: *mut c_void,
            flags: u32,
            data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(mem: *mut c_void) -> *mut c_void;
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    fn call(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
        let mut input = data.to_vec();
        let in_blob = DataBlob {
            cb_data: input.len() as u32,
            pb_data: input.as_mut_ptr(),
        };
        let mut out_blob = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        let ok = unsafe {
            if protect {
                CryptProtectData(
                    &in_blob,
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out_blob,
                )
            } else {
                CryptUnprotectData(
                    &in_blob,
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut out_blob,
                )
            }
        };
        if ok == 0 {
            return Err("DPAPI 调用失败".into());
        }
        let result = unsafe {
            std::slice::from_raw_parts(out_blob.pb_data, out_blob.cb_data as usize).to_vec()
        };
        unsafe {
            LocalFree(out_blob.pb_data as *mut c_void);
        }
        Ok(result)
    }

    pub fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
        call(data, true)
    }

    pub fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
        call(data, false)
    }
}

#[cfg(not(windows))]
mod secure {
    pub fn protect(_data: &[u8]) -> Result<Vec<u8>, String> {
        Err("仅支持 Windows".into())
    }
    pub fn unprotect(_data: &[u8]) -> Result<Vec<u8>, String> {
        Err("仅支持 Windows".into())
    }
}

fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn from_hex(text: &str) -> Result<Vec<u8>, String> {
    if text.len() % 2 != 0 {
        return Err("hex 长度不对".into());
    }
    let mut out = Vec::with_capacity(text.len() / 2);
    for i in (0..text.len()).step_by(2) {
        let byte = u8::from_str_radix(&text[i..i + 2], 16).map_err(|e| e.to_string())?;
        out.push(byte);
    }
    Ok(out)
}

fn encrypt_token(token: &str) -> Result<String, String> {
    let encrypted = secure::protect(token.as_bytes())?;
    Ok(to_hex(&encrypted))
}

fn decrypt_token(hex: &str) -> Result<String, String> {
    let bytes = from_hex(hex)?;
    let plain = secure::unprotect(&bytes)?;
    String::from_utf8(plain).map_err(|e| e.to_string())
}

// ---------- 对外状态 / 环境 ----------

fn build_status() -> EngineStatus {
    let exe = find_claude_exe();
    let version = exe.as_deref().and_then(version_of);
    let config = load_config();
    let now = chrono_like_now();
    let has_token = config
        .token_enc
        .as_deref()
        .and_then(|v| decrypt_token(v).ok())
        .is_some()
        && config
            .token_expires_at
            .map(|exp| exp > now)
            .unwrap_or(false);
    EngineStatus {
        installed: exe.is_some(),
        path: exe.as_ref().map(|p| p.display().to_string()),
        version,
        has_gateway_token: has_token,
        gateway_base: Some(configured_base(&config)),
        model: Some(
            config
                .model
                .clone()
                .unwrap_or_else(|| DEFAULT_MODEL.to_string()),
        ),
        token_expires_at: config.token_expires_at,
    }
}

fn chrono_like_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[tauri::command]
pub async fn engine_status() -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(build_status)
        .await
        .map_err(|e| e.to_string())
}

/// 给 Claude CLI 子进程准备网关环境；没有 token 时返回 None（走用户自己的登录）。
pub fn gateway_env() -> Option<GatewayEnv> {
    let config = load_config();
    let enc = config.token_enc.as_deref()?;
    let token = decrypt_token(enc).ok()?;
    let expires = config.token_expires_at.unwrap_or(0);
    if expires > 0 && expires <= chrono_like_now() {
        log("engine: 内测 token 已过期，走本机登录");
        return None;
    }
    Some(GatewayEnv {
        base_url: configured_base(&config),
        token,
        model: config.model.clone(),
    })
}

// ---------- 一键安装 ----------

fn run_powershell(script: &str) -> Result<String, String> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ]);
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().map_err(|e| format!("启动安装器失败: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    if output.status.success() {
        Ok(stdout.trim().to_string())
    } else {
        let detail = format!("{}\n{}", stdout.trim(), stderr.trim());
        let detail: String = detail.trim().chars().take(1200).collect();
        Err(if detail.is_empty() {
            format!("安装器退出码 {}", output.status.code().unwrap_or(-1))
        } else {
            detail
        })
    }
}

#[tauri::command]
pub async fn install_claude() -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        if find_claude_exe().is_some() {
            log("engine: CLI 已存在，跳过安装");
            return Ok(build_status());
        }
        log("engine: 开始安装 Claude Code CLI");
        let script = r#"
$ErrorActionPreference = 'Stop'
[Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
if (Get-Command winget -ErrorAction SilentlyContinue) {
  winget install --id Anthropic.ClaudeCode -e --accept-source-agreements --accept-package-agreements
} else {
  irm https://claude.ai/install.ps1 | iex
}
"#;
        match run_powershell(script) {
            Ok(output) => {
                log(&format!(
                    "engine: 安装器结束，输出 {} 字",
                    output.chars().count()
                ));
            }
            Err(e) => log(&format!("engine: 安装器失败 {e}")),
        }
        let status = build_status();
        if status.installed {
            Ok(status)
        } else {
            Err("安装器已运行，但还没检测到 claude.exe。请重开终端或点「重新检测」。".into())
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

// ---------- 内测码兑换 ----------

#[derive(Debug, Deserialize)]
struct RedeemResponse {
    ok: bool,
    #[serde(default)]
    token: String,
    #[serde(default)]
    expires_at: i64,
    #[serde(default)]
    daily_limit: Option<u32>,
    #[serde(default)]
    error: Option<String>,
}

fn http_post_json(url: &str, body: &str) -> Result<(u16, String), String> {
    #[cfg(windows)]
    use std::os::windows::process::CommandExt;

    let mut cmd = Command::new("curl.exe");
    cmd.args([
        "--silent",
        "--show-error",
        "--max-time",
        "20",
        "-X",
        "POST",
        "-H",
        "Content-Type: application/json",
        "--data-binary",
        "@-",
        "-w",
        "\n%{http_code}",
        url,
    ])
    .stdin(std::process::Stdio::piped())
    .stdout(std::process::Stdio::piped())
    .stderr(std::process::Stdio::piped());
    #[cfg(windows)]
    {
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("启动 curl 失败: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(body.as_bytes())
            .map_err(|e| format!("写入请求失败: {e}"))?;
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !output.status.success() && stdout.trim().is_empty() {
        return Err(if stderr.is_empty() {
            "网关请求失败".into()
        } else {
            format!("网关请求失败: {stderr}")
        });
    }
    let mut lines = stdout.trim_end().rsplitn(2, '\n');
    let code: u16 = lines
        .next()
        .and_then(|v| v.trim().parse().ok())
        .ok_or("网关返回格式不对")?;
    let body = lines.next().unwrap_or("").to_string();
    Ok((code, body))
}

fn redeem_at(base: &str, code: &str) -> Result<RedeemResponse, String> {
    let url = format!("{base}/auth/redeem");
    log(&format!("engine: 兑换内测码，网关 {base}"));
    let payload = serde_json::json!({ "code": code }).to_string();
    let (status, body) = http_post_json(&url, &payload)?;
    if status != 200 {
        let message = serde_json::from_str::<RedeemResponse>(&body)
            .ok()
            .and_then(|r| r.error)
            .unwrap_or_else(|| "内测码无效或网关不可用".into());
        return Err(message);
    }
    let parsed: RedeemResponse =
        serde_json::from_str(&body).map_err(|e| format!("网关返回解析失败: {e}"))?;
    if !parsed.ok || parsed.token.is_empty() {
        return Err(parsed.error.unwrap_or_else(|| "内测码无效".into()));
    }
    Ok(parsed)
}

#[tauri::command]
pub async fn redeem_invite(code: String) -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let code = code.trim().to_string();
        if code.is_empty() {
            return Err("请输入内测码".into());
        }
        let config = load_config();
        let base = configured_base(&config);
        let parsed = redeem_at(&base, &code)?;
        let mut next = config;
        next.gateway_base = Some(base);
        next.token_enc = Some(encrypt_token(&parsed.token)?);
        next.token_expires_at = Some(parsed.expires_at);
        next.daily_limit = parsed.daily_limit;
        save_config(&next)?;
        log("engine: 内测 token 已保存（加密）");
        Ok(build_status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn clear_engine_token() -> Result<EngineStatus, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mut config = load_config();
        config.token_enc = None;
        config.token_expires_at = None;
        config.daily_limit = None;
        save_config(&config)?;
        log("engine: 已清除内测 token");
        Ok(build_status())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "yishu-engine-test-{tag}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn finds_native_install_before_npm() {
        let root = temp("native");
        let home = root.join("home");
        let appdata = root.join("roaming");
        std::fs::create_dir_all(home.join(".local/bin")).unwrap();
        std::fs::create_dir_all(appdata.join("npm/node_modules/@anthropic-ai/claude-code/bin"))
            .unwrap();
        std::fs::write(home.join(".local/bin/claude.exe"), b"x").unwrap();
        std::fs::write(
            appdata.join("npm/node_modules/@anthropic-ai/claude-code/bin/claude.exe"),
            b"y",
        )
        .unwrap();

        let found = find_claude_in(&Roots {
            home: Some(home.clone()),
            appdata: Some(appdata),
            localappdata: None,
            path_var: None,
            override_path: None,
        });
        assert_eq!(found, Some(home.join(".local/bin/claude.exe")));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn override_path_wins() {
        let root = temp("override");
        let exe = root.join("custom-claude.exe");
        std::fs::write(&exe, b"x").unwrap();
        let found = find_claude_in(&Roots {
            home: None,
            appdata: None,
            localappdata: None,
            path_var: None,
            override_path: Some(exe.clone()),
        });
        assert_eq!(found, Some(exe));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_returns_none() {
        let root = temp("missing");
        let found = find_claude_in(&Roots {
            home: Some(root.join("home")),
            appdata: Some(root.join("roaming")),
            localappdata: Some(root.join("local")),
            path_var: Some(std::ffi::OsString::new()),
            override_path: None,
        });
        assert!(found.is_none());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn hex_roundtrip() {
        let bytes = vec![0u8, 1, 15, 16, 255];
        assert_eq!(from_hex(&to_hex(&bytes)).unwrap(), bytes);
        assert!(from_hex("abc").is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_roundtrip() {
        let secret = b"sk-ant-test-token";
        let encrypted = secure::protect(secret).unwrap();
        assert_ne!(encrypted, secret);
        assert_eq!(secure::unprotect(&encrypted).unwrap(), secret);
    }

    #[test]
    fn configured_base_trims_slash() {
        let config = EngineConfig {
            gateway_base: Some("https://example.com/ai/".into()),
            ..Default::default()
        };
        assert_eq!(configured_base(&config), "https://example.com/ai");
    }

    #[cfg(windows)]
    #[test]
    fn config_roundtrip_keeps_token_encrypted() {
        let root = temp("config");
        let path = root.join("ai-engine.json");
        let enc = encrypt_token("v1.test-token").unwrap();
        assert_ne!(enc, "v1.test-token");
        let config = EngineConfig {
            gateway_base: Some("https://example.com/ai".into()),
            token_enc: Some(enc.clone()),
            token_expires_at: Some(1_900_000_000),
            ..Default::default()
        };
        save_config_at(&path, &config).unwrap();
        let loaded = load_config_at(&path);
        assert_eq!(loaded.token_enc.as_deref(), Some(enc.as_str()));
        assert_eq!(decrypt_token(loaded.token_enc.as_deref().unwrap()).unwrap(), "v1.test-token");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn redeem_at_parses_gateway_token() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let body = r#"{"ok":true,"token":"v1.1.abc.sig","expires_at":1900000000,"daily_limit":42}"#;
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 8192];
            let _ = stream.read(&mut buf);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        });
        let parsed = redeem_at(&format!("http://127.0.0.1:{port}"), "YISHU-BETA-1").unwrap();
        assert_eq!(parsed.token, "v1.1.abc.sig");
        assert_eq!(parsed.expires_at, 1_900_000_000);
        assert_eq!(parsed.daily_limit, Some(42));
        server.join().unwrap();
    }

    #[test]
    fn gateway_settings_are_removed_on_drop() {
        let root = temp("settings");
        let gateway = GatewayEnv {
            base_url: "https://example.com/ai".into(),
            token: "v1.test".into(),
            model: Some("claude-sonnet-5-5".into()),
        };
        let settings = gateway.write_settings(&root).unwrap();
        let path = settings.path().to_path_buf();
        assert!(path.is_file());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("https://example.com/ai"));
        assert!(text.contains("v1.test"));
        drop(settings);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}

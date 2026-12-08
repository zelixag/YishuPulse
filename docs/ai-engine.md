# AI 引擎与内测网关（SDD）

> 决策日期：2026-12-03
> 状态：客户端与网关已实现并通过本地联调；待部署网关 + 配置真 Key + 域名 HTTPS
> 关联：`docs/tauri-migration.md`、`desktop/src-tauri/src/claude.rs`、`gateway/`

## 1. 目标

内测用户不需要预先安装 Claude Code CLI，也不需要自己准备 API Key：

1. 首次启动检测 CLI；缺失时卡片给「一键安装」入口，调用官方安装器。
2. 安装完成后，用户输入内测邀请码；客户端向网关换取短期 token。
3. 之后所有 Claude 调用走网关：真 API Key 只存在服务器，客户端只持有可撤销的短期 token。
4. 网关按 token / 邀请码做每日请求额度与 `max_tokens` 上限，防止盗刷。
5. 用户也可以选择「用自己的 Claude 订阅登录 / 自己的 Key」，不经过网关。

## 2. 非目标

- 不把 Claude Code CLI 打进 MSI（体积、更新、再分发许可都不合适）。
- 不把真 API Key 写进安装包、客户端配置或日志。
- 不做完整计费/充值系统；内测期用邀请码 + 请求额度。
- 不在首版适配 opencode（保留为后续备用引擎）。

## 3. 架构

```
YishuPulse (Windows)
  └─ Claude CLI 子进程
       ├─ ANTHROPIC_BASE_URL=https://<domain>/ai
       ├─ ANTHROPIC_AUTH_TOKEN=<beta token>
       └─ ANTHROPIC_MODEL=claude-sonnet-5-5（可配）
            │ TLS
            ▼
Nginx (443) ── /ai/ ──► 127.0.0.1:5180 (Node 网关)
                              │ 校验 token / 额度
                              │ 替换为真 x-api-key
                              ▼
                        api.deepseek.com/anthropic（或 api.anthropic.com）
```

- 网关只绑定 `127.0.0.1:5180`，由 Nginx 终止 TLS；不对公网直接暴露端口。
- 真 Key 放 `/etc/yishu-ai.env`（root 600），systemd 读取，不进仓库。
- 网关用 Node 内置 `http`/`https`/`crypto`，零新增依赖；流式响应直接 pipe。
- 客户端配置存 `%USERPROFILE%\YishuPulse\ai-engine.json`；token 用 DPAPI 加密，不落日志。

## 4. 客户端流程

### 4.1 引擎检测

按顺序查找：

1. `YISHU_CLAUDE_PATH` 环境变量（验收/高级用户覆盖）
2. `%USERPROFILE%\.local\bin\claude.exe`（官方 native 安装，不需要 Node）
3. `%APPDATA%\npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe`（npm 安装）
4. `PATH` 中的 `claude.exe`（用 `where`/`SearchPathW` 解析）
5. `%LOCALAPPDATA%\Programs\claude\claude.exe`（如官方安装器换路径）

检测结果写入 `logs/desktop.log`，但不记录 token/key。

### 4.2 一键安装

优先级：

1. `winget install --id Anthropic.ClaudeCode -e --accept-source-agreements --accept-package-agreements`
2. `powershell -NoProfile -ExecutionPolicy Bypass -Command "irm https://claude.ai/install.ps1 | iex"`

**不依赖 Node.js**：官方 native 安装器自带运行时，装到 `%USERPROFILE%\.local\bin\claude.exe`；winget 包也是 native。npm 方式（`npm install -g @anthropic-ai/claude-code`）只在检测到本机已有 Node 时作为兜底，不是主路径。Git for Windows 也不是必需：没有 Git Bash 时 Claude Code 使用 PowerShell 作为 shell；奕舒的 Agent 本身直接执行 PowerShell。

安装前卡片明确提示：会从 Anthropic 官方渠道下载并执行安装器；用户点「安装」才执行。安装过程显示进度/日志摘要，完成后自动重新检测。安装失败给出手动命令。

### 4.3 内测 token

- 卡片显示「内测码」输入框；提交到 `POST /ai/auth/redeem`。
- 网关校验邀请码，返回 `{ token, expires_at, daily_limit }`。
- 客户端用 DPAPI 加密 token，存 `ai-engine.json`；不写 `logs/`。
- 调用时设置子进程环境：
  - `ANTHROPIC_BASE_URL=<gateway_base>`
  - `ANTHROPIC_AUTH_TOKEN=<token>`
  - `ANTHROPIC_MODEL`（默认 `claude-sonnet-5-5`；网关可用 `MODEL_OVERRIDE=deepseek-flash` 重写）
- 用户选择「自己登录/自己的 Key」时，不设置上述环境，走 CLI 原有认证。

### 4.4 错误处理

- 401：token 失效/邀请码错误 → 提示重新输入内测码。
- 429：额度用完 → 显示「今日额度已用完，明天再来」+ 重置时间。
- 网关不可达 → 提示检查网络，并给出「用我自己的 Key」入口。
- 不把网关错误原文直接展示给用户（可能含内部信息），只展示映射后的中文。

## 5. 网关接口

### 5.1 `POST /auth/redeem`

请求：`{ "code": "YISHU-XXXX" }`
响应：`{ "ok": true, "token": "...", "expires_at": 1730000000, "daily_limit": 200 }`

- 邀请码来自 `YISHU_INVITE_CODES`（逗号分隔）。
- token = HMAC-SHA256(secret, code + expiry)，Base64URL；服务端无需存 token。
- 默认 30 天有效；可配置。
- 同一邀请码可限制每日请求数；不做一次性消耗（内测方便重装）。

### 5.2 `POST /v1/messages`（以及 `/v1/*`）

- 校验 `Authorization: Bearer <token>` 或 `x-api-key: <token>`。
- 校验每日额度（按 token 的 code 维度计数）。
- 请求体 JSON：限制 `max_tokens`（默认 4096，可配），拒绝超限模型或未知路径。
- 转发到上游（当前 DeepSeek 的 Anthropic 兼容端点 `https://api.deepseek.com/anthropic`，也可切回 `https://api.anthropic.com`），注入真 `x-api-key`，移除客户端 token。
- 流式响应（`text/event-stream`）直接 pipe，不缓冲整段。
- 记录元数据：时间、邀请码哈希、路径、状态码、请求数；**不记录 prompt/response 正文**。
- 日计数器存 `/var/lib/yishu-ai/usage.json`，按 UTC 日期滚动。

### 5.3 `GET /health`

返回 `{ ok: true }`，不暴露额度/Key。

## 6. 安全红线

- 真 Key 只在服务器环境变量；客户端、仓库、日志、错误信息中都不出现。
- 网关必须 HTTPS（Nginx）；除 `localhost` 调试外拒绝 http base URL。
- token 可撤销：换 `YISHU_GATEWAY_SECRET` 即全部失效。
- 每日额度 + `max_tokens` 上限 + 可选全局日上限；429 不重试。
- 不记录用户对话内容；只记录请求元数据。
- 客户端 token 用 DPAPI 加密；导出日志前先脱敏。
- 安装器只允许官方 `claude.ai` / `winget` 来源；执行前用户确认。

## 7. 验收

- [ ] 干净 Windows 10/11（无 CLI）首次启动：卡片出现「安装 Claude Code」；点安装后能检测到 `claude --version`。
- [ ] 输入有效内测码：`ai-engine.json` 生成，token 加密；聊天/Agent 经网关成功返回。
- [ ] 无效内测码：401，卡片中文提示，不泄露内部错误。
- [ ] 额度用完：429，卡片提示重置时间；次日恢复。
- [ ] 网关断开：卡片提示「用我自己的 Key」入口；CLI 原有登录仍可用。
- [ ] 日志与安装包中搜索不到真 Key / token 明文。
- [ ] 网关流式响应不被缓冲，首字延迟与直连相近。
- [ ] 单元测试：路径检测、token 签名/校验、额度计数、max_tokens 截断、路径白名单。

## 8. 部署

- 服务器：现有 Vultr `<server-ip>`；Node 网关 systemd 服务 `yishu-ai`，监听 `127.0.0.1:5180`。
- **2026-12-03 已部署**：`/opt/yishu-ai/server.mjs`、`/etc/systemd/system/yishu-ai.service`、`/etc/yishu-ai.env`（600，Key 暂空）；服务 active；Nginx `yishu` server block 已加 `/ai/` 反向代理；`curl -H 'Host: yishu.jccvvvip.com' http://<server-ip>/ai/health` 返回 `{"ok":true,"upstream_configured":false}`。
- 待办：`yishu.jccvvvip.com` DNS A 记录 → certbot HTTPS → 写入真 Key → 重启服务 → 真对话验收。
- Nginx：在 `yishu.jccvvvip.com` / 新域名 server block 增加 `location /ai/`（见 `gateway/deploy/nginx-yishu-site.conf`）。
- 环境文件 `/etc/yishu-ai.env`：
  ```
  UPSTREAM_BASE=https://api.deepseek.com/anthropic
  UPSTREAM_API_KEY=sk-...（DeepSeek 官方 Key）
  MODEL_OVERRIDE=deepseek-flash
  YISHU_GATEWAY_SECRET=<random 32 bytes>
  YISHU_INVITE_CODES=YISHU-BETA-1,YISHU-BETA-2
  PORT=5180
  DAILY_REQUEST_LIMIT=80
  MAX_TOKENS=3072
  ```
- 证书：等域名 A 记录就绪后 certbot；在此之前客户端 base URL 指向 `https://fund.jccvvvip.com` 的临时路径不可取（不要改 fund 服务），因此内测网关等新域名/子域名 HTTPS 就绪后再发。
- 密钥轮换：更新 env 后 `systemctl restart yishu-ai`；旧 token 全部失效（secret 变化）。

## 9. 联调记录（2026-12-03）

- [x] 本地网关 `node gateway/server.mjs` + `node --test gateway/server.test.mjs` 7 项通过
- [x] 卡片「AI 引擎」面板：检测到本机 Claude CLI（已安装），显示内测码输入
- [x] UI 点击兑换 → `redeem_invite` → 网关 `/auth/redeem` → DPAPI 加密写入 `ai-engine.json`
- [x] `--settings` 覆盖验证：本机 `~/.claude/settings.json` 被 CC Switch 写成
      `ANTHROPIC_BASE_URL=http://127.0.0.1:15721`，仅设进程环境变量会被覆盖；
      改用临时 `settings.json` + `--settings` 后，CLI 请求正确进入本地网关
      （网关日志出现 `POST /v1/messages`）
- [x] 临时 settings 随调用结束自动删除（`TempSettings` Drop）
- [ ] 真 Key + 域名 HTTPS 后完整对话验收
- [ ] Windows 干净机（无 CLI）一键安装验收

### 9.1 DeepSeek 上游（2026-12-03）

- DeepSeek 官方提供 Anthropic 兼容端点：`https://api.deepseek.com/anthropic`，
  模型 `deepseek-flash`；网关已把 `UPSTREAM_BASE` 切到该地址，`MODEL_OVERRIDE=deepseek-flash`。
- 首个用户提供的 Key 被 DeepSeek 返回 `401 authentication_error`（尾号 `6a73`），
  原因是文件里是 `ANTHROPIC_API_KEY=` + 36 位值，疑似 CC Switch/代理 token；
  用户重新提供 `sk-...` 官方 Key 后，直连 `POST /anthropic/v1/messages` 返回 200，
  `model=deepseek-flash`，回复 `ok`。
- HTTPS：`certbot --nginx -d yishu.jccvvvip.com` 已签发，`https://yishu.jccvvvip.com/`
  200，HTTP 301；`/ai/health` 返回 `upstream_configured:true`。
- 真实 Claude Code CLI → `https://yishu.jccvvvip.com/ai` → DeepSeek 返回 `cli-e2e-ok`
  （使用临时 `--settings`，未打印 token/Key）。
- 网关路径拼接已修复：`new URL('/v1/messages', '.../anthropic')` 会丢掉 `/anthropic`，
  改为保留 base path；单测覆盖 `POST /anthropic/v1/messages` 与模型重写。

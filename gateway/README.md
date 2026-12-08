# YishuPulse 内测网关

Claude Code CLI → 本网关 → `api.deepseek.com/anthropic`（或 `api.anthropic.com`）。真 API Key 只放在服务器环境变量里；客户端只拿短期 token。

零第三方依赖，Node 18+（服务器可直接用系统 Node）。

## 本地调试

```bash
# 终端 1：网关
UPSTREAM_BASE=https://api.deepseek.com/anthropic \
UPSTREAM_API_KEY=sk-... \
MODEL_OVERRIDE=deepseek-flash \
YISHU_GATEWAY_SECRET=dev-secret \
YISHU_INVITE_CODES=YISHU-BETA-1 \
PORT=5180 \
node gateway/server.mjs

# 终端 2：兑换内测码
curl -s http://127.0.0.1:5180/auth/redeem \
  -H 'content-type: application/json' \
  -d '{"code":"YISHU-BETA-1"}'

# 用返回的 token 调一次（会真实消耗 API 额度）
curl -s http://127.0.0.1:5180/v1/messages \
  -H "authorization: Bearer <token>" \
  -H 'content-type: application/json' \
  -d '{"model":"deepseek-flash","max_tokens":128,"messages":[{"role":"user","content":"你好"}]}'
```

客户端本地联调：设置 `YISHU_GATEWAY_BASE=http://127.0.0.1:5180` 启动 Tauri，卡片输入内测码即可。

## 测试

```bash
node --test gateway/server.test.mjs
```

覆盖：内测码兑换、无 token/过期 token、真 Key 替换、`max_tokens` 截断、流式透传、每日额度 429、路径/模型白名单、health 不泄露 Key。

## 生产部署

1. 服务器创建用户与目录：

```bash
useradd --system --home /opt/yishu-ai --shell /usr/sbin/nologin yishu-ai
mkdir -p /opt/yishu-ai /var/lib/yishu-ai
chown -R yishu-ai:yishu-ai /opt/yishu-ai /var/lib/yishu-ai
```

2. 上传 `server.mjs` 到 `/opt/yishu-ai/server.mjs`。

3. 写 `/etc/yishu-ai.env`（**root 600，绝不进仓库**）：

```ini
UPSTREAM_API_KEY=sk-...（DeepSeek 官方 Key）
UPSTREAM_BASE=https://api.deepseek.com/anthropic
YISHU_GATEWAY_SECRET=<openssl rand -hex 32>
YISHU_INVITE_CODES=YISHU-BETA-1,YISHU-BETA-2
# 生产环境请换成随机码，例如：
# YISHU_INVITE_CODES=$(for i in 1 2 3 4 5; do printf 'YISHU-%s' $(openssl rand -hex 4); done | paste -sd,)
PORT=5180
HOST=127.0.0.1
DAILY_REQUEST_LIMIT=80
GLOBAL_DAILY_LIMIT=400
MINUTE_REQUEST_LIMIT=20
MAX_TOKENS=3072
MODEL_OVERRIDE=deepseek-flash
USAGE_FILE=/var/lib/yishu-ai/usage.json
```

4. 安装 systemd：

```bash
cp deploy/yishu-ai.service /etc/systemd/system/
systemctl daemon-reload
systemctl enable --now yishu-ai
systemctl status yishu-ai --no-pager
curl -s http://127.0.0.1:5180/health
```

5. Nginx：把 `deploy/nginx-yishu-ai.conf` 的 location 加到 HTTPS server block，`nginx -t && systemctl reload nginx`。

6. 客户端 base URL 指向 `https://<domain>/ai`。验证：

```bash
curl -s https://<domain>/ai/health
```

## 额度与轮换

- 每个内测码每天 `DAILY_REQUEST_LIMIT` 次；全局 `GLOBAL_DAILY_LIMIT` 次；每分钟 `MINUTE_REQUEST_LIMIT` 次。
- 单次请求 `max_tokens` 被截到 `MAX_TOKENS`；`MODEL_OVERRIDE` 可强制使用更便宜的模型。
- 改 `YISHU_GATEWAY_SECRET` 后重启，所有旧 token 立即失效。
- 改 `YISHU_INVITE_CODES` 后重启，新增/移除内测码生效。
- 网关不记录 prompt/response 正文，只记录时间、内测码哈希、路径、状态码、耗时。

## 红线

- 不要把 `ANTHROPIC_API_KEY` 写进客户端、仓库、日志或聊天。
- 不要在没有 HTTPS 的域名上发内测 token。
- 不要关闭每日额度/全局额度后公开内测。

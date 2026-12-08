# YishuPulse Ops V1

> 2026-12-03 · 轻量内测运营台
> 入口：`https://yishu.jccvvvip.com/ops/`（Nginx Basic Auth）
> 用户名：`yishu`；密码在服务器 `/etc/nginx/yishu-ops.htpasswd`，本地备份见 `.secrets/ops-password.txt`（gitignored）
> 状态：2026-12-03 V1 已上线；网关 `/ai/ops/*` 由 Nginx Basic Auth 保护

## 目标

把内测码管理和用量从 SSH 里解放出来，给一个人也能看懂的运营面板。

## 范围

- 内测码列表：码、今日已用、剩余、复制
- 新增内测码：一次一个/多个（逗号或换行）
- 禁用内测码：立即失效（已发出的 token 也失效）
- 今日用量：单码 / 全局；重置时间
- 网关状态：上游是否配置、模型、单次 max_tokens
- 快捷入口：Umami 看板、官网、下载包、小红书 5 张图/zip
- 文案入口：本地 `docs/xiaohongshu-launch.md` 说明（不把全文塞进公网）

## 非目标

- 不做用户系统/登录注册
- 不做内容日历/CMS；内容排期继续用飞书
- 不做支付、订单、客服工单
- 不把真 API Key 或用户对话暴露到前端

## 鉴权

- Nginx Basic Auth 保护 `/ops/` 与 `/ai/ops/`
- 用户：`yishu`；密码随机生成，`/etc/nginx/yishu-ops.htpasswd` root:www-data 640
- 网关 `/ops/*` 只监听 127.0.0.1，由 Nginx 反代；不额外做客户端 token
- 页面不写入任何密钥；只显示内测码（本身是分发凭证）

## 接口

### `GET /ops/status`

```json
{
  "ok": true,
  "date": "2026-12-03",
  "upstream_configured": true,
  "model": "deepseek-flash",
  "max_tokens": 3072,
  "daily_limit": 80,
  "global_daily_limit": 400,
  "total_used": 12,
  "invite_codes": [
    { "code": "YISHU-xxxx", "used": 3, "remaining": 77 }
  ],
  "reset_at": 1798900000
}
```

### `POST /ops/codes/add`

请求：`{ "codes": ["YISHU-NEW1", "YISHU-NEW2"] }`
响应：同 `GET /ops/status`

### `POST /ops/codes/remove`

请求：`{ "code": "YISHU-xxxx" }`
响应：同 `GET /ops/status`

- 码格式：`[A-Za-z0-9][A-Za-z0-9_-]{5,63}`
- 最多 100 个；重复自动忽略
- 码列表持久化到 `/var/lib/yishu-ai/invite-codes.json`
- **首次启动**：文件不存在时用 `YISHU_INVITE_CODES` 种子并写入文件；之后以文件为准
  （改 env 不再生效；通过运营台改）

## 页面

- 深色 HUD，和官网一致
- 顶部：网关状态、日期、上游/模型
- 左：内测码表格；右：新增/禁用、用量、快捷入口
- 操作后局部刷新，不整页跳转
- 失败显示中文错误，不泄露内部堆栈

## 验收

- [ ] 未登录访问 `/ops/` 返回 401
- [ ] 登录后看到当前 5 个码与用量
- [ ] 新增码后，官网验证框/客户端可兑换
- [ ] 禁用码后，旧 token 请求返回 401
- [ ] 页面不出现 API Key
- [ ] 网关单测覆盖 add/remove/status

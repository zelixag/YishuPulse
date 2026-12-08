# Windows 内测分发说明

> 更新：2026-12-04 · 安装包 0.1.0（未签名 MSI）

## 下载

- 官网：https://yishu.jccvvvip.com/
- 直链：https://yishu.jccvvvip.com/downloads/YishuPulse_0.1.0_x64_en-US.msi
- 大小：2.8 MB
- SHA256：`9a0b7d70d90328542820cd46a559712c0e23640ca4d399e5dd5d4447789dc482`

安装包**不包含** Claude Code CLI，也不包含任何 API Key。首次启动会在卡片里引导一键安装 Claude Code CLI。

## 2026-12-04 更新

- 意图入口改为 AI 语义路由：模型理解后选择工具（16 个白名单），不再用正则/关键词；
  「c盘这两天就花了10g 是啥原因」会直接进入 C 盘诊断。
- 清理清单改为独立弹窗（P0/P1/P2 分组、勾选后只执行白名单隔离动作）。
- 新增空闲磁盘地图：应用运行时利用你离开电脑的空档，低优先级只读记录 C 盘目录占用、
  最近 7 天写入和增量；每 5 分钟先落一份“部分地图”，清理弹窗顶部可查看空间去向，
  不再只看到“不到 1GB 可清理”。
- 清理弹窗新增置顶的「空间去向 · 怎么处理」建议卡：WSL/Docker 虚拟磁盘、系统还原点、
  WinSxS、pagefile/hiberfil、构建缓存等大额占用会给具体步骤和命令（仅建议、不自动执行）。
- 新增「搬到 D 盘」窗口：workspace、下载/桌面/文档/视频/图片、Cargo/Gradle/pnpm 缓存、
  Rust target 等候选；勾选确认后复制校验、搬 D 盘并在原路径留 junction，manifest 可撤销。
  下载/桌面/文档/图片/视频搬完会自动把 Windows 系统默认路径指向 D 盘（撤销指回）。
  系统目录、AppData/Roaming/Packages、WSL/Docker 不进入自动搬家。
- 新增「文件落盘提醒」：C 盘用户目录出现 ≥100MB 的新文件时，卡片会弹出提醒，建议保存/
  搬到 D 盘；已是 junction 的目录跳过。写入后 15 秒内提醒，不是保存前拦截。

## 用户需要什么

- Windows 10/11 x64（建议 22H2 以上）
- WebView2（Win10/11 通常已自带）
- 联网：首次安装 CLI、以及后续 AI 对话都需要
- 内测码（每个用户一个，私发；不要公开）。官网下载区提供验证框，只验证不消耗额度；官网不公开码。

不需要：Node.js、Git for Windows、管理员权限（native 安装器装到用户目录）。

## 首次安装步骤（可直接转发给内测用户）

1. 下载 MSI。
2. SmartScreen 提示时点「更多信息 → 仍要运行」（安装包未签名，这是正常的）。
3. 安装完成后，按 `Alt+Shift+Y` 打开卡片。
4. 卡片里会显示「AI 引擎 · 未安装」；点「一键安装」，等待官方 Claude Code 安装器完成（可能需要几分钟）。
5. 安装完成后，把私发给你的内测码填进去，点「兑换」。
6. 输入「你好」测试；能看到回复即成功。

## 给内测用户的一段话（可直接复制）

```
【YishuPulse 内测】
下载：https://yishu.jccvvvip.com/downloads/YishuPulse_0.1.0_x64_en-US.msi

1. SmartScreen 提示时点「更多信息 → 仍要运行」
2. 安装后按 Alt+Shift+Y 打开卡片
3. 卡片里点「一键安装」装 Claude Code CLI（不需要 Node，也不用自己登录 Claude）
4. 输入我私发给你的内测码
5. 输入「你好」测试

不需要自己的 Claude 订阅或 API Key；内测码走服务端的 DeepSeek 额度。
反馈请发：Windows 版本 + 出错截图/文案；不要发 ai-engine.json。
```

## 当前内测额度

- 默认模型：`deepseek-flash`（服务端网关，HTTPS）
- 每个内测码：80 次/天
- 全局：400 次/天
- 单次请求：最多 3072 output tokens
- 网关不记录对话正文，只记录时间、邀请码哈希、路径、状态码、耗时
- 真 API Key 只在服务器 `/etc/yishu-ai.env`，客户端只有 DPAPI 加密的短期 token

## 已知限制（分发时请说明）

- **未签名**：SmartScreen 会拦；没有代码签名证书。
- **首次启动要联网装 CLI**：安装包只有 2.8MB，CLI 是官方安装器现装的；网络差时可能失败，点「重新检测」重试。
- **没有自动更新**：内测包不会自己升级。
- **后台 C 盘地图需要积累**：应用启动后只在用户空闲时低优先级扫描，首次完整遍历可能需要数十分钟；地图完成前，提问仍走限时扫描，可能显示“截断”。
- **应用索引不随包分发**：`apps-index.json` 是本机缓存；首次使用主要靠内置应用画像 + 网页版兜底。本机应用启动的覆盖度可能不如开发者机器。
- **网关依赖服务器与 DeepSeek Key**：Key 失效/欠费时 AI 会报「内测服务配置异常」；桌面、壁纸、健康监控不受影响。
- **单实例 / 托盘**：重复启动会静默退出并呼出卡片；退出会还原壁纸和任务栏。
- **暂未做干净 VM 验收**：代码路径和单测已过，但正式大范围分发前建议在一台没有 Node/Claude Code 的 Windows VM 上完整走一遍。

## 内测码管理

查看当前内测码（不要公开）：

```bash
ssh root@<server-ip> "grep '^YISHU_INVITE_CODES=' /etc/yishu-ai.env"
```

增加/更换内测码：编辑 `/etc/yishu-ai.env` 的 `YISHU_INVITE_CODES`（逗号分隔），然后：

```bash
systemctl restart yishu-ai
```

## 用户反馈要收集什么

- Windows 版本、是否有 Node、是否装过 Claude Code
- 一键安装是否成功；失败时卡片上的错误文案
- 网关报错时的时间点
- `%USERPROFILE%\YishuPulse\logs\desktop.log`（不要发 API Key）
- 不要收集 `ai-engine.json`（含加密 token）

## 发布前检查清单

- [x] MSI Defender 扫描无威胁
- [x] MSI 内无 API Key（Key 只在服务器）
- [x] HTTPS 官网与网关可用
- [x] 真实 Claude CLI → HTTPS 网关 → DeepSeek 返回 200（`cli-e2e-ok`）
- [x] 网关单测 9 项、Rust 单测 73 项
- [ ] 干净 Windows VM（无 Node / 无 Claude Code）完整安装验收
- [ ] 至少 1 个真实内测用户完整走通

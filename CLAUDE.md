# CLAUDE.md

## 编码红线

- 仓库里所有 `.ps1` 必须保存为 **UTF-8 with BOM**。Windows PowerShell 5.1 会把无 BOM 的 UTF-8 中文脚本按 GBK 解析，直接语法报错（实测踩过：UIA 测试脚本因此无法执行）。`tools/ui-smoke.ps1` 是纯 ASCII 例外，不要往里加中文。
- 入口脚本必须留在仓库根目录：`YishuPulse.ps1` 用 `$MyInvocation.MyCommand.Path` 推导 `$rootDir`，`logs/`、`.yishu-session/`、`semantic-launcher.ps1` 都相对它解析。想搬进 `src/` 必须先改 `$rootDir` 的取值，并同步下面三处写死路径。

## 路径写死点（改名 / 搬家必改）

- 计划任务 `YishuPulse`（登录自启）的 Action 参数
- 计划任务 `PC-Metabolism-Evening`（每日代谢）的 Action 参数
- `launch_pulse.vbs` 里的绝对路径

不在这三处同步改，自启 / 代谢会静默失效。改完用 `Get-ScheduledTask -TaskName YishuPulse` 看 Actions 验证。

## 运行时的怪现象（不是 bug，不要"修"）

- 单实例：互斥锁 `Local\YishuPulseDesktopWidget`，重复启动会静默 exit 0，不是启动失败。
- 卡片窗口懒创建：只有 `Alt+Y` / 托盘双击才 Show；FindWindow / UIA 找不到它时先触发热键。
- 壁纸窗口被 `SetParent` 进 WorkerW（桌面图标下层），EnumWindows / FindWindow 找不到它是正常的；截图按屏幕坐标抓。
- 本机双屏：截主屏中心必须用 `[System.Windows.Forms.Screen]::PrimaryScreen.Bounds`；`VirtualScreen` 中心会落到副屏，截不到桌面大外星人（实测）。
- explorer 重启后壁纸会自动重挂到新 WorkerW（`Update-Telemetry` 里有逻辑），不要重复写。

## UI 自动化

- `[System.Windows.Forms.SendKeys]` 在本机非前台上下文注入不可靠（`Alt+Y` 实测无效）；用 `keybd_event` 注入。
- 验证入口：`tools/ui-smoke.ps1`（UIA：热键开卡片 → 提问 → 轮询 AskBtn 文案恢复 + 读取 ReplyText）。靠"按钮文案从 思考中… 变回 问奕舒"判断完成，不依赖中文字面量。
- 想按 PID 找残留进程时注意：查询命令自身的命令行里也含关键字，会匹配到自己。

## Claude CLI 对接（Invoke-ClaudeAsk / ClaudeRunner）

- 问题必须走 stdin（UTF-8，StreamWriter），不要拼命令行参数——中文和引号会炸。
- 用户全局 `~/.claude/settings.json` 的 `env` 会覆盖进程环境变量（本机 CC Switch 就把
  `ANTHROPIC_BASE_URL` 写成 `http://127.0.0.1:15721`）。走内测网关时必须写临时
  `settings.json` 并传 `--settings`；只设 `cmd.env("ANTHROPIC_BASE_URL", ...)` 不生效（实测）。
- `-c`（continue）在没有历史会话的目录会自动新开，不报错；会话目录固定 `.yishu-session/`。
- 人设提示词要写正向约束（称呼"你"、禁止亲昵 / 亲属称谓、忽略冲突人设）。只写"不要叫老公"压不住用户级 CLAUDE.md（实测会被带跑）。
- 调用是异步的：内嵌 C# `ClaudeRunner` 后台线程跑进程，`DispatcherTimer` 每 500ms 轮询；150s 超时用 `Cancel()` 杀进程。不要改成同步等待，WPF 界面会假死。
- 成功时忽略 stderr；本机 CLI 会往 stderr 打 `[claude-code:unrecognized_model]` 噪音，失败展示时要过滤掉。

## 动画

- 嘴型开合由 90ms 的 `Step-BreathFrame` 驱动：`$script:claudeAsking` 或回复后 9 秒（`$script:talkUntil`）内动。`$script:talkPhase` 每帧只加一次——卡片和壁纸共用，重复加会让两处频率不一致。
- 卡片高度跟着 `ReplyBorder` / `SuggestPanel` 的可见性走（`Get-DesiredCardHeight`），不要写死 228 / 258。

## 意图路由

- 所有用户输入统一走 `src-tauri/src/router.rs` 的 `route_intent`：模型输出 `{tool,args}`，
  Rust 校验工具白名单，前端按 tool 分发。不要在 `card/index.ts` 里新增正则/关键词来决定
  "这句话该调哪个工具"（曾因 `c盘这两天就花了10g` 这类说法反复漏匹配）。
- `semantic_search` 只做应用索引检索（输入联想、`launch_app` 解析应用名），它的分数不能
  用来判断意图；输入框回车必须经过 AI 路由。

## 空闲磁盘地图

- `disk_map.rs` 的后台线程只在 `win32::idle_seconds() ≥ 60s` 时推进；`scan_one` 跳过
  reparse point，只读文件元数据。不要改成启动即全盘扫、前台同步扫或读取文件内容。
- `logs/disk-map-state.json` 是断点续扫状态，`logs/disk-map.json` 是快照；每 5 分钟先落
  一份 `partial=true` 的部分地图（保留 state 继续扫），完成后写完整快照并删除 state。
  state 可能几十 MB，不要每个 30s burst 都写；改结构必须 bump `MAP_VERSION`。
- `deep_disk_snapshot_text()` 优先使用 ≤12h 的后台快照，没有才退回每个目录 90s 的
  限时扫描；不要在两条路径里重复实现目录统计。

## 陈旧文件识别（stale.rs）

- 判定只用地图里的 `newest_secs`（目录子树最新 mtime，聚合取 max）和 `modified`（≥50MB 文件），
  查询时**不要现扫**；阈值只影响查询与建议，不影响地图扫描内容。
- 可隔离项必须仍走 `quarantine_files` 的 5 个用户目录校验；AppData/Program Files 和所有目录
  一律 `advice`。不要把可隔离范围放宽到任意 C 盘路径（会误搬正在使用的应用数据）。
- `newest_secs == 0` 表示没有可用时间，**不能当成陈旧**（旧版本地图片段/无权限文件会踩到）。
- 阈值存 `logs/stale-settings.json`，默认 180 天、clamp 30..=3650；改默认值要同步
  `docs/stale-files.md` 和清理窗口的 30/90/180/365 选项。

## 清理清单生成

- 模型输出的 `paths` 常把 Windows 路径写成单反斜杠（非法 JSON）；`repair_json_strings`
  必须在 `parse_cleanup_plan` 前跑，只保留 `\"`、`\\`、`\/` 三种结构转义，其余反斜杠
  全部转义（否则 `C:\temp` 会被 JSON 解析成制表符）。删掉会导致整份清单解析失败。
- `CleanupItem.steps` 只给 `advice` 项用；前端把 advice 置顶成「空间去向 · 怎么处理」，
  P0/P1 可执行项留在下面。不要把大额系统项塞进 `quarantine_files`（steward 会拒绝）。

## C 盘搬家

- `migration.rs` 只允许白名单源路径；源路径先 `canonicalize` 再校验，防 `..`/链接绕过。
- 搬运必须先 `robocopy` 复制、递归校验文件数/字节数，通过后才删源；失败保留源。
  目录成功后建 junction，manifest 在 `D:\YishuPulse\Moved\manifest.json`，支持撤销。
- `move_candidates` 有全局锁；不要删。开发版会排除当前 exe 所在的 `target` 候选，
  避免“边跑边搬自己”。
- 删源必须先整体改名为 `<name>.yishu-deleting-<ts>`（同父目录、原子），改名失败立即中止——
  **一个文件都不许删**；改名成功后建 junction、manifest 记 `delete_state=pending`，再 best-effort 删除。
  **绝不能在删源失败后清理 D 副本**：2026-12-04 workspace 事故就是两次 `remove_dir_all` 各删掉同一批
  29 个目录，导致 C/D 同时残缺（复盘见 `docs/migration-safety-fix.md`）。
- 完成/撤销/清理副本的完整性校验必须以 manifest 的原始 `size_bytes`/`files` 为基线，不能对比
  “当前源”（源可能已被部分删除，会把双残误判为完整）。
- staged 残留只允许删源父目录下、名字为 `<源名>.yishu-deleting-*` 的路径；重试逻辑在
  `retry_pending_cleanups()`（启动 + 每 6h），不得扩大到任意路径。
- 已知文件夹（下载/桌面/文档/图片/视频）搬完会 `SHSetKnownFolderPath` 指向 D，撤销指回源；
  浏览器自存的下载目录偏好不保证跟随，需要用户手动改一次。
- 不要加“自动搬/后台批量搬”；必须用户在搬家窗口勾选确认。系统目录、AppData/Roaming、
  AppData/Local/Packages、WSL/Docker vhdx 只给建议，不进 `migration` 候选。

## 文件落盘提醒

- `file_watch.rs` 每 15s 轮询用户可见目录（下载/桌面/文档/视频/图片 + 用户根目录），
  只对 ≥100MB 的新文件/增长触发；junction 目录跳过（文件已在 D）。不要扫 AppData，
  也不要想做成“保存前拦截”（需要文件系统过滤驱动）。
- 提醒经 `show_card_message` eval `window.__yishuFileAlert`；卡片函数改名要同步 Rust。

## AI 引擎 / 内测网关

- 真 `ANTHROPIC_API_KEY` 只放服务器 `/etc/yishu-ai.env`（600），绝不进安装包、客户端配置、日志或聊天。
- 客户端 `ai-engine.json` 只存 DPAPI 加密后的短期 token；`.yishu-engine/` 的临时
  `claude-settings-*.json` 含明文 token，用完即删，两处都已 gitignore。
- 网关入口：`gateway/server.mjs`；部署与额度说明见 `gateway/README.md`，设计见 `docs/ai-engine.md`。
- 内测码在服务器环境变量里；不要在公开文案/仓库里写真实内测码。

## 图标 / 打包

- 换 `src-tauri/icons/` 后只跑 `tauri build` 不会更新 exe/任务栏图标：`tauri-build`
  缓存的 `resource.rc` 仍是旧的；必须 `touch src-tauri/build.rs`（或
  `cargo clean -p yishu-pulse-desktop`）再打包。验证：从 MSI 解包 exe，
  `Icon.ExtractAssociatedIcon` 看图标（实测踩过）。

## 数据

- `logs/`、`shortcuts-backup/`、`.yishu-session/`、`apps-index.json`、`apps-usage.json` 都是运行时数据，已 gitignore，删除会自动重建。
- `quarantine/` 是 C 盘管家隔离区：只移动、不删除；撤销依赖每个子目录的 `manifest.json`，不要手动清理。

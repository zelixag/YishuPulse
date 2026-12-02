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
- `-c`（continue）在没有历史会话的目录会自动新开，不报错；会话目录固定 `.yishu-session/`。
- 人设提示词要写正向约束（称呼"你"、禁止亲昵 / 亲属称谓、忽略冲突人设）。只写"不要叫老公"压不住用户级 CLAUDE.md（实测会被带跑）。
- 调用是异步的：内嵌 C# `ClaudeRunner` 后台线程跑进程，`DispatcherTimer` 每 500ms 轮询；150s 超时用 `Cancel()` 杀进程。不要改成同步等待，WPF 界面会假死。
- 成功时忽略 stderr；本机 CLI 会往 stderr 打 `[claude-code:unrecognized_model]` 噪音，失败展示时要过滤掉。

## 动画

- 嘴型开合由 90ms 的 `Step-BreathFrame` 驱动：`$script:claudeAsking` 或回复后 9 秒（`$script:talkUntil`）内动。`$script:talkPhase` 每帧只加一次——卡片和壁纸共用，重复加会让两处频率不一致。
- 卡片高度跟着 `ReplyBorder` / `SuggestPanel` 的可见性走（`Get-DesiredCardHeight`），不要写死 228 / 258。

## 数据

- `logs/`、`shortcuts-backup/`、`.yishu-session/`、`apps-index.json`、`apps-usage.json` 都是运行时数据，已 gitignore，删除会自动重建。

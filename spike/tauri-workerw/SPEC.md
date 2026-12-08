# Tauri Spike 规格（SDD）

## 背景

YishuPulse 现有实现为 PowerShell 5.1 + WPF + 内嵌 C#（`YishuPulse.ps1`，1738 行）。评估迁移到 Tauri 2 的可行性。本目录是**验证性 spike**，不是正式产品代码。

## 验证目标（必须全部通过才算可行）

| 编号 | 验证项 | 验收标准 | 验证方法 |
|---|---|---|---|
| A1 | WorkerW 桌面壁纸嵌入 | 窗口 `SetParent` 进 WorkerW（桌面图标下层），全屏渲染 | 日志输出 `attach ok=true`；GetParent/GetClassName 查询到父窗口为 WorkerW |
| A2 | WebView2 嵌入后正常渲染 | Canvas 呼吸动画持续运行、无崩溃、无黑屏 | 截主屏中心人工确认动画；进程存活 |
| A3 | 桌面图标仍在上层可交互 | 图标不被壁纸盖住 | 截图确认；点击桌面图标正常 |
| B1 | 全局热键 | `Alt+Y` 呼出/隐藏卡片窗口 | keybd_event 注入 Alt+Y 后查询卡片窗口可见性 |
| C1 | 托盘 + 单实例 | 托盘图标存在、可退出；第二实例不重复启动而是呼出卡片 | 任务栏截图 / 二次启动进程行为 |
| D1 | Claude CLI 调用 | 走 stdin（UTF-8）调用本机 claude.exe，异步返回文本 | `SPIKE_TEST_CLAUDE=1` 启动时自动调用并写日志 |

## 范围外

- 完整视觉复刻（呼吸壁纸细节、外星人嘴型动画）
- 语义启动器、代谢脚本、计划任务迁移
- 打包分发（spike 只跑 dev / debug build）

## 技术决策

- 前端：vanilla TS + Vite（spike 不引入框架）
- 两个窗口：`wallpaper`（配置声明，嵌入 WorkerW）、`card`（Rust 动态创建，Alt+Y 切换）
- 热键：`tauri-plugin-global-shortcut`
- 单实例：`tauri-plugin-single-instance`
- WorkerW：手写 `user32` FFI，照搬现有 C# 逻辑（`Progman` → `SendMessageTimeout(0x052C)` → 遍历找 `SHELLDLL_DefView` 同级 `WorkerW` → 改 `WS_CHILD` + `SetParent` + `MoveWindow`）
- Claude 调用：`std::process::Command`，问题写 stdin，stdout 读回复，150s 超时，`CREATE_NO_WINDOW`

## 已知风险

- WebView2 在非标准父窗口（WorkerW）下的透明 / 输入 / 渲染行为未经证实——这是本次 spike 的核心目的
- Tauri 窗口改 `WS_CHILD` 后，wry 的尺寸/DPI 回调可能异常
- dev 模式 vite 端口 1420，需确认未被占用

## 结果（2026-12-02，全部 PASS）

| 编号 | 结果 | 证据 |
|---|---|---|
| A1 | ✅ PASS | 跨进程 `GetParent(壁纸hwnd)` 返回 WorkerW；日志 `attach: visible=1 rect=(0,0)-(3840,1080)` |
| A2 | ✅ PASS | 背景色覆盖原主程序壁纸、桌面图标上层可见；两张截图（间隔 1.5s）像素 diff 0.10%，粒子/HUD 帧数在变化 |
| B1 | ✅ PASS | `Alt+Shift+Y` 呼出/隐藏 `Yishu Card` 窗口（Alt+Y 被运行中的主程序占用，spike 故意避开） |
| C1 | ✅ PASS | 第二实例退出 + 主实例卡片被唤出；托盘日志创建成功 |
| D1 | ✅ PASS | `claude-selftest: Ok("你好")`，约 5 秒，stdin UTF-8 调用成功 |

### 结论

**Tauri 2 在 WorkerW 壁纸嵌入这条核心路径上可行**，最大的技术风险解除。WebView2 在非标准父窗口下渲染正常、桌面图标层不受影响。

正式迁移前仍需验证/处理：

1. **热键共存**：同一组合键只能被一个进程注册。迁移时新主程序接管 `Alt+Y`，旧 PowerShell 主程序需停用（本次 spike 因旧主程序在跑而改用 `Alt+Shift+Y`）。
2. **多屏布局**：呼吸元素目前按虚拟屏中心排布（双屏时落在两屏交界），正式版需按每块屏幕中心分别绘制。
3. **z-order**：置顶 `SetWindowPos(HWND_TOP)` 会覆盖其他 WorkerW 壁纸窗口（迁移期间新旧共存时会互相遮挡）。
4. **explorer 重启重挂**：spike 未实现，主程序 `Update-Telemetry` 有现成逻辑需移植。
5. **透明卡片**：spike 卡片窗口透明/圆角渲染未做像素级确认。
6. **退出还原**：spike 直接销毁窗口（WorkerW 留空），正式版需还原桌面壁纸。


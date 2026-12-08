# YishuPulse Desktop（Tauri）

YishuPulse 主程序的 Tauri 2 实现，自 `spike/tauri-workerw` 升级而来。迁移规格与阶段计划见 [`../docs/tauri-migration.md`](../docs/tauri-migration.md)。

## 开发

```bash
pnpm install
pnpm tauri dev
```

> 开发服固定端口 1420（`strictPort`）。启动前确认端口未被残留进程占用：
> `netstat -ano | grep ":1420"`；有残留则 `taskkill //F //PID <pid>`。

## 当前状态

M1 系统壳已通过：WorkerW 壁纸嵌入（跨进程父窗口校验）、卡片懒创建、`Alt+Shift+Y`
切换、托盘、单实例、退出还原原壁纸、Claude 自检（人设 + stdin + `.yishu-session`）。

M2a 壁纸视觉先行完成（原 M4 部分提前）：单窗口铺虚拟屏、按显示器分面板绘制；
主屏含原壁纸 36% 融合、暗角、呼吸光环、三环、大外星人、18 光点、底部波纹与状态药丸；
副屏仅原壁纸 + 暗角 + 光环；90ms 非对称呼吸与旧版参数一致。
状态药丸已接实时 CPU/内存/C盘与按时段/负载的主题选择。

M3 卡片视觉与基础交互完成：按旧版 WPF XAML 复刻布局、配色、毛玻璃与光晕；
灵珠呼吸/涟漪/嘴型、状态徽章、波浪、实时指标、代谢日志摘要、
立即代谢/下载归档/早报日志、问奕舒回复区（4000 字截断 + 错误噪音过滤）、
Esc 隐藏、迷你模式（178x56）、置顶、拖动、高度自适应。
无边框窗口已关闭 DWM shadow 并清除 border/dlgframe，白边消失。
中央外星人已重构为经典灰人黑色剪影 + 大杏仁发光眼（`desktop/.verify/alien-preview.png`）。

托盘完整菜单已对齐旧版并新增：呼出/收起、桌面活体背景开关、背景风格、桌面外星人开关、
桌面图标、任务栏开关（Alt+Shift+T）、恢复快捷方式、灵珠/完整卡片、立即代谢、找奕舒、
下载归档、退出还原；左键双击托盘切换卡片。任务栏隐藏后可用 Alt+Shift+T 恢复，
退出/启动也会自动恢复，避免找不回来。

指标行新增 GPU 使用率（nvidia-smi，1.5s 缓存）；壁纸底部状态药丸同步显示 GPU。

Agent 电脑操作第一版：输入「关闭浏览器」「最小化微信」「截图」等操作类指令时，
Claude 会生成 PowerShell 方案，卡片展示完整命令，用户点「执行」后才运行。
独立 `.yishu-agent` 会话；60s 超时；格式化/关机/删除系统目录等灾难命令会被拦截。
真正的屏幕视觉 + 鼠标键盘 computer-use 尚未接入，GUI 操作目前靠 UIA/PowerShell 脚本。

意图层核心：输入框是统一入口；每句话先交给 AI 语义路由（`src-tauri/src/router.rs`），
模型只输出 `{tool,args}`，Rust 校验工具白名单后由前端分发到对应命令，不再用正则/关键词
判断意图。闲聊/解释走统一 Agent，只读查询（Get/Test/Measure/Select/Sort/Where）自动执行，
写操作才展示方案等确认。输入联想仍用本地 `semantic_search`，它只做应用索引检索，
不参与意图判断。快速路径：Bing 搜索、内存占用 Top5、语义启动应用、网页版兜底（小红书等）。

多步观察循环：`agent_step` 会根据上一步命令输出决定下一步，最多 4 步；
只读探查自动执行，写操作仍确认。执行器强制 PowerShell 输出 UTF-8，
解决了中文输出被吞、模型"看不到结果"反复重试的问题。

P2 第一个垂直场景：**整理下载文件夹**。输入「整理下载文件夹」会先扫描并预览
（文件名 → 分类），确认后移动到 `Downloads\_整理`，写 manifest 并审计；
说「撤销整理」或托盘右键「撤销上次整理」可恢复。

P2.5 **C 盘管家 V1/V2a**（2026-12-03）：输入「清理C盘临时文件 / C盘满了」会扫描
`%TEMP%`、`%LOCALAPPDATA%\Temp`、`%WINDIR%\Temp` 中 7 天前的旧文件，
预览后点「隔离」移动到 `quarantine/<timestamp>/`，写 manifest；说「撤销清理」恢复。
V2a 增加「找大文件 / 隔离区 / 恢复隔离 / 清空隔离区」：大文件从下载/桌面/文档/视频/图片
扫描 ≥100MB 文件，勾选后隔离；清空隔离区需要两次确认，Rust 端再校验。
V2b 增加 **AI 诊断 + 清理清单**：输入「C盘为什么满 / 扫描C盘 / C盘两天花了10G」时，
Rust 深度只读扫描（C:/Users、Windows、Program Files、pagefile 等）并读取空间历史，
模型生成按 P0/P1/P2 分类的清单，在独立弹窗中勾选后只执行临时文件/大文件隔离；
固定扫描仍用于「清理临时文件 / 找大文件」这类明确动作。
**空闲磁盘地图**（`src-tauri/src/disk_map.rs`）会在用户空闲时低优先级、断点续扫地
遍历 C 盘元数据，保存目录占用/最近 7 天写入/增量到 `logs/disk-map.json`；之后的诊断
优先用这份地图，不再每次被 90 秒限时扫描截断。清理弹窗顶部可展开查看地图覆盖率和
最近增长；WSL/Docker、还原点、WinSxS、pagefile 等大额占用会以置顶建议卡给出具体
处理步骤（仅建议、不自动执行）。
**C 盘搬家**（`src-tauri/src/migration.rs`）从后台地图生成可搬迁候选：workspace、
下载/桌面/文档/视频/图片、Cargo/Gradle/pnpm 等开发缓存、YishuPulse 的 Rust target；
用户在独立「搬到 D 盘」窗口勾选确认后，robocopy 复制并校验、删除源、在原路径建
junction，写 manifest 支持撤销。系统目录/AppData/Roaming/Packages/WSL/Docker 只给
建议，不自动搬。`file_watch.rs` 会在 C 盘用户目录出现 ≥100MB 新文件时弹卡片提醒，
建议保存/搬到 D 盘；已是 junction 的目录跳过。
只移动、不永久删除（清空隔离区除外，且二次确认），执行时二次校验路径；
单测见 `steward.rs`。V2b 再做重复文件与按批次恢复。

P3 身体监控已启动：后台每 10s 采样 CPU/内存/GPU/C盘，60s 更新进程摘要，
5min 扫描临时目录；卡片显示 **0~100 身体评分**、健康点与中文建议，状态变化写日志。
CPU 使用独立 10s 窗口，避免 2s 采样抖动误报 critical。

对话与执行记录写入 `logs/chat.log`（UTF-8，5MB 自动轮转），包含你、奕舒、方案、
执行命令与结果；托盘「打开对话记录」或输入「看对话记录」即可打开。

GUI 走 UIA 文本优先：`ui-bridge.ps1` 提供 `Get-YishuWindows` / `Get-YishuUiTree`
（只读、自动执行）、`Invoke-YishuUiClick` / `Set-YishuUiText` / `Focus-YishuWindow`
（需要确认）。Agent 用紧凑控件树观察界面，不截图，token 成本低；Notepad 树和
文本输入已实测（ValuePattern 不支持时用剪贴板粘贴并恢复原剪贴板）。
`cargo test` 36 通过 + 若干手动 smoke（真实索引 / 清理 / 搜索 / 内存 / 多步循环 / 整理撤销 / 健康监控）。

状态总线已贯通卡片与壁纸：`idle / thinking / speaking / sighing`。卡片提问时壁纸眼睛
收窄、扫描线/旋转弧/思维脉冲加速；回答时壁纸嘴型动 9 秒；灵珠单击进入 12 秒深呼吸；
另有随机眨眼和轻微视线漂移。状态带超时自动回落，卡片隐藏也不会卡死。

语义启动器核心已完成：加载 `apps-index.json`（168 条）+ 内置动作 + 50+ 应用画像，
2-gram 模糊评分 + 用量加权；卡片输入即出候选，回车或「打开」启动，启动后用
ShellExecuteW 并写回 `apps-usage.json`。任务栏隐藏/显示也做成语义动作，
直接输入「隐藏任务栏 / 显示任务栏」即可，不依赖托盘；互斥意图会过滤掉相反候选。
`cargo test` 19 通过 + 1 个真实索引 smoke。新旧对照截图在 `.verify/`（已 gitignore，仅本地验收用）。

```powershell
# 上电验证（先 pnpm tauri dev；带 YISHU_TEST_CLAUDE=1 可验证 Claude）
powershell -NoProfile -ExecutionPolicy Bypass -File .\verify-m1.ps1
```

下一步 M2：Claude 完善 + 语义启动器（先写 Rust 单测）。M4 剩余：空闲/专注/自动代谢联动、
sigh/care/clean/recovered 状态与 explorer 重挂。

## 打包（Windows 内测）

```bash
pnpm tauri build --bundles msi
# 产物：src-tauri/target/release/bundle/msi/YishuPulse_0.1.0_x64_en-US.msi
```

- 安装包未做代码签名，SmartScreen 会提示「更多信息 → 仍要运行」。
- AI 引擎：首次启动检测 Claude Code CLI（native / npm / PATH）；缺失时卡片提供「一键安装」，
  走官方 winget 或 `https://claude.ai/install.ps1`，**不需要 Node.js**。
- 内测额度：客户端用内测码向网关换短期 token，token 用 DPAPI 加密存
  `%USERPROFILE%\YishuPulse\ai-engine.json`；真 API Key 只在服务端。
  网关见 `gateway/`，设计见 `docs/ai-engine.md`。
- AI 调用优先走网关；没有 token 时继续使用本机 Claude 登录 / 自己的 Key。
  网关调用会写临时 `settings.json` 并通过 `--settings` 覆盖用户全局 CC Switch 配置。
- 安装版数据根为 `%USERPROFILE%\YishuPulse`；首次启动会把随包的
  `metabolize.ps1`、`ui-bridge.ps1` 释放到数据根（已存在则不覆盖）。
  `apps-index.json` 属于本机运行时数据，不随包分发；首次使用可在仓库根拷贝一份，
  或等应用索引生成器落地。
- NSIS 包当前不可用：Tauri 的 `nsis_tauri_utils` 插件会被 Windows Defender
  误报为 `Trojan:Win32/Suschil!rfn`，因此内测统一用 MSI。
- 品牌图标源在 `../docs/branding/yishu-icon.png`；改图标后运行
  `pnpm tauri icon ../docs/branding/yishu-icon.png` 重新生成 `src-tauri/icons/`，
  再打 MSI。任务栏/托盘使用同一套 default window icon，装完需重启应用才刷新。
  **换图标后只重新 build 不会更新 exe 图标**：`tauri-build` 缓存的 `resource.rc`
  还是旧的，必须 `touch src-tauri/build.rs`（或 `cargo clean -p yishu-pulse-desktop`）
  再打包，否则 exe/任务栏还是旧图标（实测）。

## 迁移期约定

- 旧主程序（根目录 `YishuPulse.ps1`）继续运行，计划任务不变。
- 新程序开发期热键为 `Alt+Shift+Y`；M8 切换后接管 `Alt+Y` / `Ctrl+Alt+Space`。
- 数据根固定为仓库根（`apps-index.json`、`apps-usage.json`、`logs/`、`.yishu-session/`），与旧程序共用。

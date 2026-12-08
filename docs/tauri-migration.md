# YishuPulse Tauri 迁移规格（SDD）

> 状态：已确认方向，M2a 壁纸、M3 卡片、M3b 状态总线、M2 语义启动器、M3c 意图层核心完成
> 依据：`spike/tauri-workerw/SPEC.md`（2026-12-02 全部验证项 PASS）
> 决策日期：2026-12-02

## 1. 背景

现有主程序为 PowerShell 5.1 + WPF + 内嵌 C#（`YishuPulse.ps1`，1738 行），并 dot-source `semantic-launcher.ps1`。Tauri 2 spike 已证明核心路径可行：WorkerW 壁纸嵌入、WebView2 渲染、全局热键、托盘/单实例、Claude CLI stdin 调用全部通过。

本规格定义从 PowerShell 主程序迁移到 Tauri 2 的正式方案。

## 2. 目标与非目标

### 目标

- 用 Tauri 2 重写**主程序 + 语义启动器**，日常使用行为与现有版本等价。
- 保持现有数据文件、Claude 会话、日志格式兼容，迁移不丢上下文。
- 可随时回滚到旧 PowerShell 主程序。

### 非目标（本次不做）

- 不重写 `metabolize.ps1`（继续由 Tauri 以子进程调用，计划任务保持原样）。
- 不做打包分发/自动更新（首版本地 release 构建即可）。
- 不在第一阶段做像素级视觉复刻（见 M7）。

## 3. 已确认决策

| 决策 | 结论 |
|---|---|
| 迁移范围 | 主程序 + 语义启动器；`metabolize.ps1`、计划任务保留 PowerShell |
| 工程落位 | 新建 `desktop/`，与根目录旧脚本并存；旧程序保留到 M8 退役 |
| 视觉节奏 | P1 先功能平替，P2 再视觉复刻 |
| 前端框架 | 沿用 spike 的 vanilla TS + Vite，不引入框架 |
| 热键共存 | 开发/验收期新程序用 `Alt+Shift+Y`（旧程序占用 Alt+Y / Ctrl+Alt+Space）；M8 切换后接管 `Alt+Y` |

## 4. 功能基线（验收清单）

| # | 模块 | 现有行为 | Tauri 实现 |
|---|---|---|---|
| F1 | 壁纸嵌入 | WorkerW、覆盖虚拟屏、桌面图标下层 | Rust FFI，沿用 spike 验证过的逻辑 |
| F2 | 双屏布局 | 每块屏独立面板；主屏光环/三环/大外星人/光点/底部波纹/状态药丸，副屏仅光环 | 每块屏一个 canvas 图层，按物理屏幕边界绘制 |
| F3 | 呼吸节律 | 90ms 帧驱动；非对称呼吸 38% 吸气/8% 保持/54% 呼气；周期随主题 1.9~6s 平滑过渡 | 前端 rAF 驱动，保留同一呼吸曲线 |
| F4 | 主题/状态 | sigh/high/focus/care/night/dusk/dawn/calm/recovered/clean 十态，颜色联动卡片+壁纸 | 前端主题表 + Rust 每 2s 遥测事件 |
| F5 | 原壁纸融合 | 原桌面壁纸 36% 透明度垫底；可切换纯净深空 | 读取注册表壁纸路径，作为 `<img>` 底图或纯色 |
| F6 | 卡片窗口 | 376 宽、动态高度、透明圆角、拖动、置顶切换、Esc/热键隐藏、迷你模式 178x56 | Tauri 透明窗口 + 前端 CSS |
| F7 | 卡片内容 | 外星人头像/嘴型/光环/波纹、CPU/内存/C盘、摘要、代谢/归档/日志按钮、回复区（复制/关闭）、语义建议、输入框、问奕舒 | 前端组件 + invoke 命令 |
| F8 | 指标采集 | CPU%、内存%、C 盘剩余，2s 刷新 | Win32 FFI：GetSystemTimes / GlobalMemoryStatusEx / GetDiskFreeSpaceExW |
| F9 | 空闲/节律 | 空闲≥180s 记欢迎；空闲≥300s 且 4h 未代谢且 TEMP 旧文件≥60MB 自动代谢；专注≥55min 提醒 | GetLastInputInfo + 相同判定逻辑 |
| F10 | 语义启动器 | 加载 `apps-index.json`、内置动作/系统应用、2-gram 模糊评分、用量加权、回车启动、`apps-usage.json` 持久化 | Rust 移植评分算法；索引加载保持 JSON 兼容 |
| F11 | 应用索引 | 仓库内无生成器（当前 `apps-index.json` 为既有缓存） | **新增生成器**：扫描用户/公共桌面与开始菜单 `.lnk`，解析目标/参数/工作目录；见开放问题 |
| F12 | Claude 对话 | `-c -p --output-format text --append-system-prompt <人设>`，stdin UTF-8，cwd `.yishu-session/`，150s 超时，错误过滤 `unrecognized_model`，回复截断 4000 字，回复后嘴型 9s | Rust `run_claude`，参数与行为逐项对齐；人设提示词原样保留 |
| F13 | 托盘 | 呼出/壁纸开关/风格切换/图标隐藏/恢复快捷方式/迷你模式/代谢/找奕舒/归档/退出还原 | Tauri tray + 菜单事件 |
| F14 | 热键 | Alt+Y、Ctrl+Alt+Space | 开发期 Alt+Shift+Y；M8 换回 |
| F15 | 单实例 | 互斥锁静默退出；重复启动呼出卡片 | single-instance 插件 |
| F16 | 系统动作 | 启动 metabolize.ps1、打开归档、打开日志、隐藏/显示桌面图标（注册表 HideIcons + SHChangeNotify）、恢复快捷方式、Antigravity 剪贴板桥接 | Rust 命令；注册表读写用 FFI/reg.exe，剪贴板用 Win32 |
| F17 | 退出还原 | 停计时器、卸热键、关壁纸、恢复原壁纸（SystemParametersInfo SPI_SETDESKWALLPAPER） | 退出钩子 |
| F18 | explorer 重启重挂 | `Update-Telemetry` 检测 WorkerW 失效后重新附加 | Rust 定时检测 + 重挂 |
| F19 | 日志/异常 | `logs/metabolize.log` 摘要解析；`logs/pulse-error.log` 未处理异常 | Rust panic hook + 前端错误上报命令 |
| F20 | 冒烟测试 | `tools/ui-smoke.ps1`（UIA 热键→提问→轮询回复） | 新增 Tauri 版冒烟脚本（热键+窗口可见性+Claude 自检），保留旧脚本至退役 |

## 5. 目标架构

```
desktop/
├── package.json / vite.config.ts / index.html / tsconfig.json
├── src/
│   ├── main.ts            # 按窗口 label 分发
│   ├── wallpaper/         # 呼吸、主题、外星人、光点、波纹、状态药丸
│   ├── card/              # 卡片 UI、建议、对话、动作
│   └── shared/            # 类型、主题表、invoke 封装
└── src-tauri/
    ├── src/
    │   ├── lib.rs         # builder、setup、命令注册
    │   ├── win32.rs       # FFI：WorkerW、窗口、指标、空闲、剪贴板、注册表
    │   ├── claude.rs      # CLI 调用
    │   ├── semantic.rs    # 索引加载/生成、评分、启动、用量
    │   ├── system.rs      # 代谢、归档、日志、图标、快捷方式、Antigravity
    │   └── telemetry.rs   # 2s 采样、主题判定、空闲/自动代谢
    └── ...
```

- 窗口：`wallpaper`（配置声明）与 `card`（懒创建，透明、置顶、无边框）。
- 数据根 `YISHU_ROOT`：启动时从 exe 向上查找含 `YishuPulse.ps1` 的目录；找不到回退 `%USERPROFILE%\YishuPulse`；支持环境变量覆盖。所有数据/日志/会话路径相对该根解析，与旧程序完全一致。
- 前后端通信：Rust 每 2s `emit` 遥测事件；前端 `invoke` 触发动作；Claude 调用异步返回。

## 6. 阶段与验收

### M0 工程脚手架（2026-12-02 完成）

- [x] `desktop/` 创建，`pnpm install` 通过；`cargo check` 通过（55.6s）
- [x] 改名正式化：crate `yishu-pulse-desktop`、identifier `com.yishu.pulse.desktop`、日志/托盘文案
- [x] `pnpm tauri dev` 上电验证（M1 完成）
- [x] `spike/` 保持不动，作为验证档案
- 开发环境注意：Git Bash 的 PATH 不含 `~/.cargo/bin`，编译前先
  `export PATH="$HOME/.cargo/bin:$PATH"`；dev server 端口 1420，停任务后按项目
  CLAUDE.md 检查 node 残留。

### M1 窗口与系统壳（2026-12-02 核心通过）

验证脚本：`desktop/verify-m1.ps1`（跨进程检查，不依赖截图）。

- [x] wallpaper 嵌入 WorkerW（跨进程 GetParent：实际父=WorkerW；rect 3840x1080）
- [x] card 懒创建、Alt+Shift+Y 切换、单实例呼出
- [x] 单实例：第二实例退出并呼出卡片
- [x] 退出：恢复原壁纸（`YISHU_AUTO_EXIT` 验收钩子验证：`exit: 已还原桌面壁纸`）
- [x] Claude 自检（人设提示词、`-c -p --output-format text`、stdin、`.yishu-session`）
- [x] Rust 单测：数据根解析 2/2 通过
- [ ] 卡片细节：Esc 隐藏、拖动、置顶切换、迷你模式（并入 M3）
- [ ] 托盘完整菜单（并入 M3/M5）

### M2a 壁纸视觉先行（2026-12-02 用户要求插队）

> 背景：M1 的壁纸是占位动画（单圈光 + 粒子 + HUD），与旧版 WPF 视觉差距大。
> 用户决定把原 M4 的壁纸视觉提前，同时验证「双屏分面板绘制」和「WebView2 复杂 canvas
> 渲染」这两个未验证风险。本阶段先静态主题（calm），遥测/主题联动仍留在 M4。

- [x] 单窗口铺虚拟屏，按显示器矩形逐屏裁切绘制（旧版同架构：每屏一个 panel）
- [x] 主屏：原壁纸 36% 融合、暗角、呼吸光环、三环、大外星人、18 光点、底部波纹 + 状态药丸
- [x] 副屏：原壁纸融合、暗角、光环（无三环/外星人/光点/波纹）
- [x] 90ms 定步呼吸（38% 吸气 / 8% 保持 / 54% 呼气），主题色/节律参数从旧版移植
- [x] 原壁纸通过 asset protocol 加载（启用 Tauri 官方 `protocol-asset` 特性，无第三方新增依赖）
- [x] 截图对照旧版：主屏中心、副屏中心各一张（`.verify/compare-visual.png`、`compare-footer.png`）
- [x] 更新 README 当前状态
- 验证记录（2026-12-02，PID 51472）：主屏 1920x1080、副屏 1920x1080，
  壁纸 36% 融合与外星人/三环/光点/波纹/药丸均与旧版对齐；副屏光环居中于副屏自身；
  `attach: ok=true rect=(0,0)-(3840,1080)`，`orig_wallpaper=img0.jpg`。
- 本阶段刻意保留的差异：状态药丸暂不显示 CPU/内存/C盘（M4 遥测），主题固定 calm（M4 联动）。

### M3b 状态总线与生命感（2026-12-02）

- [x] Rust 共享状态：`idle / thinking / speaking / sighing`，带超时自动回落
- [x] 卡片提问 → `thinking`；回复 → `speaking` 9s；灵珠单击 → `sighing` 12s
- [x] 壁纸响应：思考时眼睛收窄、头内扫描线、旋转弧、思维脉冲、光环加速
- [x] 说话时壁纸嘴型动画；`sighing` 半闭眼 + 6s 慢呼吸
- [x] 随机眨眼（3~8s）与轻微视线漂移
- [x] 状态药丸显示「思考中… / 回应中 / 深呼吸中」
- [ ] 语义启动器 M2（下一步）

### M3c 意图层（2026-12-02 核心完成）

- [x] 统一入口：聊天和操作都从一个输入框进入，用户不用猜该按回车还是点按钮
- [x] 明确操作意图走专用规划器（稳定输出 JSON），闲聊/解释走统一 Agent
- [x] 只读查询自动执行：Get/Test/Measure/Select/Sort/Where 等无需确认，直接返回结果
- [x] 写操作/关闭/清理仍展示方案并等待用户点「执行」
- [x] 快速路径：Bing 搜索、内存 Top5、语义启动应用、网页版兜底（小红书等）
- [x] 聊天拒绝自动转执行模式（"没有权限/你在地址栏输入"等触发重规划）
- [x] 对话/执行记录：`logs/chat.log`（UTF-8，5MB 轮转），记录用户、AI、方案、执行、结果；
      托盘「打开对话记录」或说「看对话记录」
- [x] UIA 文本桥 `ui-bridge.ps1`：窗口列表、紧凑控件树、按控件名点击/输入/聚焦；
      Agent 用文本树观察 GUI，不截图，token 成本低；Notepad 树和输入已实测
- [x] 真实 Claude 验证：关闭浏览器、清理临时文件、浏览器搜索、内存 Top10 方案均可生成
- [x] 多步观察循环：`agent_step` 根据上一步输出决定下一步，最多 4 步；只读探查自动执行
- [x] 修复 PowerShell 中文输出编码：执行器强制 UTF-8，观察结果不再为空
- [x] 全链路 smoke：内存任务第 1 步只读查询，第 2 步直接给出占用结论
- [ ] 撤销/审计/权限分级
- [ ] 垂直场景端到端：清理电脑、整理下载文件夹

### M3d AI 语义路由（2026-12-04）

- [x] `router.rs`：用户输入先交给模型理解语义，模型只输出 `{tool,args}` JSON
- [x] Rust 校验工具白名单（16 个），未知工具/坏参数回退 `chat`，执行仍由各工具二次校验
- [x] 前端按 `tool` 分发；删除意图正则/关键词（`OPERATION_WORDS`、`isComputerOperation` 等）
- [x] 实测：「C盘为什么满」→ `cleanup_scan`；「打开C盘」→ `open_folder` 并真实打开资源管理器
- [x] 输入联想保留本地 `semantic_search`：它是应用索引检索，不做意图判断
- [ ] 路由耗时/额度观测：每次提问多一次小模型调用

### P2.6 空闲磁盘地图（2026-12-04）

- [x] `disk_map.rs`：用户空闲 ≥60s 时低优先级遍历 C 盘元数据，断点续扫
- [x] `logs/disk-map.json` 保存目录累计大小、最近 7 天写入量、Top 大文件、与上次快照增量
- [x] `deep_disk_snapshot_text()` 优先使用 ≤12h 地图，跳过 6 个 90s 限时扫描
- [x] 清理弹窗顶部可展开「后台 C 盘地图」，显示覆盖率、Top 目录和最近增长
- [x] 单测：目录聚合、增量、快照文本、state round-trip（65 通过）
- [x] 搬家：白名单/canonicalize、robocopy 校验、junction、manifest/撤销（71 通过）
- [ ] V2：USN/MFT 秒扫、按小时增量、按目录 mtime 做增量重扫

### P2.7 C 盘搬家（2026-12-04）

- [x] `migration.rs`：后台地图生成候选（workspace/用户目录/开发缓存/target/大文件）
- [x] 独立「搬到 D 盘」窗口：勾选确认、风险提示、撤销记录
- [x] 搬运：canonicalize 白名单 → robocopy → 文件数/字节校验 → 删源 → junction
- [x] `D:\YishuPulse\Moved\manifest.json` 记录与撤销
- [x] 系统目录/AppData/Roaming/Packages/WSL/Docker 只给建议，不自动搬
- [x] 单测：白名单、目标映射、move/undo、junction、manifest（73 通过）
- [ ] 逐文件进度与中断续传

### P2.8 文件落盘提醒（2026-12-04）

- [x] `file_watch.rs`：每 15s 轮询用户可见目录，C 盘新文件 ≥100MB 弹卡片
- [x] junction 目录跳过；同一路径 30 分钟不重复；迷你卡片自动展开
- [x] 真机验证：Documents 写入 110MB 测试文件，15s 内弹出提醒
- [ ] 可配置阈值、更多目录、系统 Toast

### P2 垂直场景：整理下载文件夹（2026-12-02 完成）

- [x] 扫描 Downloads 顶层文件并按图片/视频/音频/文档/压缩包/安装包/其他分类
- [x] 预览面板：文件名 → 分类，执行前可取消
- [x] 确认后移动到 `Downloads\_整理\<分类>`，写 manifest 到 `_整理\.manifests`
- [x] 撤销：卡片说「撤销整理」，或托盘右键「撤销上次整理」
- [x] 审计日志 `logs/agent-actions.log`
- [x] Rust 测试：分类、计划、应用移动、撤销恢复（34 通过）
- [ ] 清理电脑（隔离区 + 撤销）
- [ ] 下载整理的多级/按日期策略

### P2.5 C 盘管家 V1（2026-12-03 完成）

- [x] 扫描 `%TEMP%` / `%LOCALAPPDATA%\Temp` / `%WINDIR%\Temp` 中 7 天前旧文件
- [x] 预览 Top 20；点「隔离」移动到 `quarantine/<timestamp>/`，写 manifest
- [x] 说「撤销清理」恢复最新隔离；原路径冲突自动加 `(restored N)`
- [x] 只移动、不永久删除；执行时二次校验路径；锁定文件跳过并计数
- [x] Rust 单测：旧文件过滤、隔离/撤销、越界路径拒绝（48 通过）
- [x] 真机扫描：500 个旧临时文件 / 69.1 MB，卡片显示「C盘管家 · 待隔离」
- [x] V2a：大文件扫描/勾选隔离、隔离区查看、二次确认清空（2026-12-03）
- [ ] V2b：重复文件（哈希）、按批次恢复、隔离区管理页

### P3 身体监控（2026-12-02 完成）
- [x] 后台线程每 10s 采样 CPU / 内存 / GPU / C盘 / 进程摘要（60s）/ 临时目录（5min）
- [x] 健康状态：0~100 身体评分 + good / attention / warning / critical + 中文建议
- [x] 卡片「身体状态」行：健康点 + 评分/摘要；tooltip 显示进程数/临时占用/最高内存应用
- [x] 状态变化写 `logs/desktop.log`（health: ...）
- [x] 健康 CPU 使用独立 10s 窗口，避免卡片/壁纸 2s 采样互相打断导致 100% 误报
- [x] 临时目录扫描带 5 万条目上限，避免卡住
- [ ] 自动隔离清理/吐纳（临时文件移入隔离区，可撤销）
- [ ] 健康日志面板与周报

### P4 软件侦察：缺什么，先推荐再装（2026-12-03 需求确认，待实现）

> 用户目标：如果奕舒感知到用户在用电脑或对话中缺少某个软件，就去找性价比最合适的软件，帮用户下载安装。
> 这是「AI 原生处理软件」的关键场景，但也是安全风险最高的场景，必须先立边界再实现。

**触发**

- 打开文件时没有关联应用（如 `.mkv` / `.psd` / `.7z`）
- 用户明确说「缺个 XX」「帮我装个能 XX 的软件」
- Agent 执行任务时发现依赖缺失（如没有 `ffmpeg`、没有解压工具）

**流程**

1. 识别缺口：文件类型、任务意图、系统已安装列表（注册表 / winget list）
2. 找候选：官方渠道优先——微软商店、winget、软件官网、开源仓库 Releases
3. 评分：免费/开源优先；许可证、价格、体积、隐私政策、维护活跃度、国内网络可达性、是否捆绑
4. 推荐卡片：最多 3 个候选，写清「为什么选它」「价格」「许可证」「下载来源」
5. 用户确认后：官方渠道下载或 `winget install`，校验数字签名/哈希
6. 安装：默认交互式安装；只有用户显式勾选才静默安装
7. 记录：安装包来源、版本、哈希、时间写入 `logs/agent-actions.log`；提供卸载入口

**红线**

- 只允许官方域名、微软商店、winget、GitHub Releases；禁止破解版、绿色版、聚合下载站
- 安装前必须展示发布者、版本、大小、许可证、价格；默认不静默安装
- 拦截捆绑安装器、虚假下载按钮；发现「高速下载器」直接拒绝
- 不自动付费、不自动填写账号、不绕过许可证
- 写操作确认；安装失败要给出可读原因，不反复重试

**验收**

- 缺 VLC 打开 `.mkv` → 推荐 VLC（免费开源）与 PotPlayer（免费闭源）→ 用户选择 → winget 安装 → 验证可播放
- 推荐卡片能说明「性价比」依据；安装记录可查；可卸载
- 无官方渠道时不推荐，明确告诉用户「找不到可信来源」

### M2 Claude + 语义启动器（2026-12-02 核心完成）

- [x] Rust 单测：评分/意图/2-gram/用量加权夹具（17 通过，1 个真实索引 smoke 忽略）
- [x] Rust 单测：JSON BOM 容忍、`apps-usage.json` 读写、日志摘要解析、根路径解析
- [x] Claude：人设、参数、stdin、超时、错误过滤、4000 字截断（M1/M3 已完成）
- [x] 语义启动器核心：加载 168 条 `apps-index.json` + 内置动作/应用（含「隐藏/显示任务栏」）+ 50+ 应用画像
- [x] 卡片建议面板：输入即出候选、Top1「↵」、回车/「打开」启动、用量写回
- [x] 启动桥：ShellExecuteW（应用、ms-settings:、URL、.lnk）
- [x] 真实索引 parity smoke：6 个查询的 Top-1 与旧版一致；
      同分候选顺序可能不同（旧版 PowerShell `Sort-Object` 对同分不稳定）
- [ ] 应用索引生成器：桌面+开始菜单 `.lnk` 扫描（需先拍板 `.lnk` 解析依赖）

### M3 卡片全功能（2026-12-02 视觉/基础交互完成）

- [x] 按旧版 WPF XAML 复刻布局、配色、字号、圆角、阴影、顶部光晕
- [x] 头部灵珠（呼吸/涟漪/嘴型）、状态徽章、波浪动画
- [x] 指标行实时 CPU/内存/C盘（`telemetry`）
- [x] 代谢日志摘要解析（`digest_line`，兼容 `archived=0 files (0MB)` 尾巴）
- [x] 立即代谢 / 下载归档 / 早报日志
- [x] 问奕舒 → 回复区 → 复制/关闭 → 9s 嘴型；4000 字截断 + `unrecognized_model` 噪音过滤
- [x] Esc 隐藏、迷你模式（178x56）、置顶、拖动、高度自适应
- [x] 热键/单实例沿用 M1
- [x] 完整托盘菜单（10 项，见 M5）
- [x] 无边框窗口去白边：关闭 DWM shadow + 清除 WS_BORDER/WS_DLGFRAME/WS_EX_WINDOWEDGE
- [x] 卡片空白处可拖动（按钮/输入框/回复文本除外）
- [x] 呼出时强制置顶（对齐旧版 Show-CompanionCard），「置顶」按钮可再关闭
- [x] 中央外星人重构：经典灰人黑色剪影 + 大杏仁形发光眼（参考用户 2026-12-02 图片）
- [ ] 语义建议/打开候选（M2）
- [ ] 代谢完成事件（当前按钮 60s 后恢复，后续改为等待子进程退出）
- 验证记录：Rust 单测 9/9；卡片截图、迷你模式、`hello` 对话、摘要与指标实测通过。
- 提前完成的 M4 部分：主题按 CPU/时段选择（high/focus/night/dusk/dawn/calm），
  壁纸与卡片共用；sigh/care/clean/recovered 等状态联动仍在 M4/M5。

### M4 壁纸功能平替 + 遥测

- [x] F2/F3/F5/F8 基础部分（双屏分面板、呼吸、原壁纸融合、CPU/内存/C盘）
- [x] 主题按 CPU/时段切换（high/focus/night/dusk/dawn/calm）
- [ ] F4 剩余状态（sigh/care/clean/recovered）
- [ ] F9 空闲/专注/自动代谢判定
- [ ] F18 explorer 重启后 5s 内重挂

### M5 系统动作与自动代谢

- [x] 托盘完整菜单（对齐旧版 1537-1589 行）：
  呼出/收起、桌面活体背景开关、背景风格切换、桌面外星人隐藏/显示、
  桌面图标隐藏/显示、任务栏隐藏/显示 (Alt+Shift+T)、恢复桌面快捷方式、
  灵珠/完整卡片、立即代谢、找奕舒（剪贴板+Antigravity 前台）、下载归档、
  退出还原；左键双击托盘切换卡片
- [x] 任务栏开关安全兜底：退出时自动恢复；启动时强制显示，防止上次异常退出后找不回来
- [x] GPU 使用率：nvidia-smi 读取（1.5s 缓存），卡片指标行与壁纸状态药丸同步；无 NVIDIA 显示 --%
- [x] Agent 电脑操作（第一版）：Claude 生成 PowerShell 方案 → 卡片展示命令 → 用户确认执行；
      独立 `.yishu-agent` 会话；60s 超时；灾难命令黑名单；关闭/最小化/点击/截图等
      操作动词自动路由到 Agent；真实规划 smoke 已生成「关闭浏览器」方案
- [ ] 屏幕视觉 + 鼠标键盘的 computer-use（后续；当前 GUI 操作靠 UIA/PowerShell 脚本）
- [x] 代谢子进程、归档、日志、图标隐藏/恢复、快捷方式恢复、Antigravity 桥接
- [x] 托盘动作验证：菜单创建日志 `tray: 已创建（完整菜单）`；Rust 单测 10/10
- [ ] 空闲自动代谢判定与旧版一致

### M6 验收

- [ ] Tauri 版冒烟脚本全绿
- [ ] 连续运行 24h 无崩溃/内存泄漏（目测任务管理器）
- [ ] Claude 会话延续（旧 `.yishu-session/` 记忆可直接用）

### M7 视觉复刻

- [ ] 外星人比例/渐变/眼睛/嘴型；三环/光环/波纹/光点轨迹；卡片渐变/阴影/圆角/迷你模式动效
- [ ] 与旧版截图并排人工比对

### M8 切换与退役

- [ ] 停旧程序 → 新程序接管 Alt+Y / Ctrl+Alt+Space
- [ ] 计划任务 Action 指向 `desktop` release exe；更新 `launch_pulse.vbs`/README/CLAUDE.md
- [ ] 旧 `.ps1` 移入 `legacy/` 或删除（保留一个版本的回滚说明）

## 7. 兼容与回滚

- M0~M7 期间旧程序继续跑，计划任务不变；新程序用备用热键，随时可关。
- 数据文件不迁移、不换格式：`apps-index.json`、`apps-usage.json`、`logs/`、`.yishu-session/`、`shortcuts-backup/` 共用。
- 回滚：结束 Tauri 进程 → `cscript //nologo launch_pulse.vbs`。

## 8. 测试策略（TDD）

- Rust 纯逻辑（评分、日志解析、路径解析、参数构造、状态机）先写失败测试再实现。
- 窗口/FFI 用集成脚本验证（沿用 spike 的跨进程检查方式），不做脆弱的 UI 自动化。
- 前端首版不做单测，靠人工验收清单 + 冒烟脚本；视觉复刻阶段用截图对照。

## 9. 风险与对策

| 风险 | 对策 |
|---|---|
| 热键只能被一个进程注册 | 开发期避开旧热键；M8 切换时先停旧程序再注册 |
| 双屏 DPI：Tauri 逻辑像素 vs Win32 物理像素 | 壁纸窗口铺虚拟屏用物理像素；前端按 devicePixelRatio 缩放；按 Screen 枚举逐屏定位 |
| WorkerW z-order 与旧壁纸互相遮挡 | 开发期新窗口置顶；正式切换后自然消失 |
| 透明卡片在 WebView2 的圆角/半透明渲染 | M1 做像素级截图验证，必要时退化为无边框矩形 |
| 退出未还原壁纸 | 退出钩子 + panic hook 双重恢复；启动时记录原壁纸 |
| 应用索引生成器缺失 | M2 实现扫描器；解析 `.lnk` 需要依赖或 COM（见开放问题） |
| 新增依赖 | 遵循全局规则：先确认再添加 |

## 10. 开放问题（需拍板）

1. **快捷方式解析**：Rust 解析 `.lnk` 建议引入 `lnk` crate（纯 Rust、体积小）；或用 `windows` crate 调 COM IShellLink（依赖更重但官方）；或保留一个 PowerShell 辅助脚本生成索引（零新依赖，但依赖 PowerShell）。
2. **系统指标**：建议不引入 `sysinfo`，直接用 kernel32 FFI（GetSystemTimes / GlobalMemoryStatusEx / GetDiskFreeSpaceExW），保持依赖最小。
3. **Tauri 版本**：沿用 spike 的 `tauri 2`，不追新。

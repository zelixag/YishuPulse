# C 盘管家 V1（SDD）

> 2026-12-03 · 第一个"文件处理"垂直场景
> 关联：`docs/product-vision.md`

## 1. 目标

让用户说一句「C 盘满了 / 清理临时文件」，奕舒能：

1. 扫描出**可安全处理的旧临时文件**
2. 给出清单和总量
3. 用户确认后移到**隔离区**（不是永久删除）
4. 说「撤销清理」能恢复
5. 全程写 manifest 和审计日志

## 2. 非目标（V1 不做）

- 不扫描整块 C 盘（慢、权限复杂）
- 不删系统文件、Program Files、用户文档
- 不做重复文件/大文件选择器（放 V2）
- 不做永久删除/清空隔离区（放 V2，且必须二次确认）
- 不碰注册表、驱动、启动项

## 3. 扫描范围

只允许：

- `%TEMP%`
- `%LOCALAPPDATA%\Temp`
- `%WINDIR%\Temp`（无权限就跳过）

规则：

- 只看修改时间早于 **7 天**的文件
- 只看普通文件（跳过目录、符号链接、0 字节）
- 单次最多遍历 50,000 个条目、最多 500 个候选
- 按大小倒序预览 Top 20
- 不跟随符号链接/目录联接，避免越界

## 4. 隔离

- 隔离区：`<data_root>/quarantine/<unix_timestamp>/`
  - `files/<index>-<name>`
  - `manifest.json`
- manifest 记录：原路径、隔离路径、文件名、大小、来源 root
- 移动优先 `rename`；跨卷失败则 `copy + remove`（仍是移动语义）
- 锁定/无权限文件：跳过并计入 failed，不强行删除
- 前端传来的 plan 不可信：执行时重新校验每个路径必须在允许的临时目录内
- 审计：`<data_root>/logs/agent-actions.log`

## 5. 撤销

- 找最新 `quarantine/*/manifest.json`
- 逐个移回原路径；原路径已存在时用 `name (restored N).ext`
- 全部成功：manifest 改名为 `manifest.undone.<ts>.json`
- 部分失败：写回剩余失败项，返回失败数
- 审计：`<data_root>/logs/agent-actions.log`

## 6. 交互

输入：

- 「C盘满了」「清理C盘」「清理临时文件」「腾空间」「瘦身」

流程：

1. 卡片显示「正在扫描 C 盘临时文件…」
2. 有候选：方案面板标题「C盘管家 · 待隔离」，预览文件名/大小/来源
3. 按钮「隔离」→ 执行；「取消」→ 清空
4. 完成后回复摘要 + 隔离区路径
5. 「撤销清理 / 恢复隔离」→ 恢复最新 manifest

## 7. 数据结构

```rust
StewardCandidate { path, name, size, modified, root }
StewardPlan { summary, candidates, total_files, total_bytes }
StewardResult { summary, moved, failed, quarantine_dir, manifest }
```

## 8. 安全红线

- 只移动，不删除
- 只允许三个临时目录
- 只处理 7 天前文件
- 执行时二次校验路径，不信任前端
- 锁定文件不强行处理
- 不碰系统/用户文档
- 失败要可读，不静默

## 9. 验收

- [x] Rust 单测：只扫旧文件、隔离/撤销恢复内容、拒绝越界路径
- [x] `cargo test --lib` 48 通过
- [x] 真机扫描：500 个旧临时文件 / 69.1 MB，卡片显示待隔离
- [ ] 真机点击「隔离」→ 撤销（需在可控临时目录做，避免动用户正在用的 temp）
- [ ] 隔离区 UI 列表/清空（V2）
- [ ] 大文件/重复文件（V2）

## 10. V2a 已实现（2026-12-03）

- 大文件扫描：`Downloads / Desktop / Documents / Videos / Pictures`，阈值 100MB，
  最多 100 个候选；卡片勾选后调用 `quarantine_large_files`，不默认全选。
- 隔离区查看：`隔离区` 显示批次数/文件数/总量；`恢复隔离` 恢复最新一批。
- 清空隔离区：`清空隔离区` 两次确认，Rust 端再校验 `confirm == "清空"`；
  只删除 `<data_root>/quarantine/` 下的内容，不碰原文件。
- Rust 单测：大文件阈值过滤、选中隔离、隔离区列表/清空、越界拒绝；共 50 项通过。
- 真机扫描：9 个 ≥100MB 文件 / 2.16 GB，卡片正常勾选。
- 未做：重复文件（需要哈希，放 V2b）、按批次逐个恢复、隔离区 UI 页面（当前用输入指令）。

## 11. AI 诊断层（2026-12-03）

> 用户要求：不要做成鲁大师式的固定规则，底层要 AI 驱动。

- 默认输入「C盘为什么满 / 分析C盘 / C盘空间去哪了」**不再直接套固定扫描**，而是：
  1. Rust 工具采集只读磁盘快照（C盘总量/已用/空闲、AppData Local/Roaming、Downloads、
     Desktop/Documents/Videos/Pictures、TEMP、npm/pnpm 缓存、SoftwareDistribution、≥100MB 大文件）
  2. 快照交给模型，一次分析出「结论 + Top3 证据 + 建议」
  3. 模型不执行命令；只有用户明确说「清理临时文件 / 找大文件」才走确定性工具
- 快照限制：每个目录独立限时/计数，避免一个大目录吃光预算；仍可能截断，模型必须
  说明「未定位」，不能猜。
- 已知局限：当前快照不覆盖 Windows/Program Files/pagefile 全量；实测能定位约 21.5GB，
  其余 306GB 需要下一步做 MFT/USN 快速全盘扫描或接入 WizTree/TreeSize 同类能力。
- 单测 55 通过；真机诊断输出为自然语言，且能发现 Downloads 重复安装包、AppData
  Roaming 多余 claude.exe 等。

## 12. AI 清理清单 + 空间记忆（2026-12-04）

> 2026-12-04 起，下面这些说法不再靠关键词列表命中：统一由 `router.rs` 把用户语义
> 路由到 `cleanup_scan`，再由本节的扫描/清单流程执行。

- 输入「C盘为什么满 / C盘两天花了10G / 扫描C盘」：
  1. 只读深度扫描 C:/Users、Windows、Program Files、ProgramData、回收站、pagefile，并补充
     7 天前临时文件、≥100MB 大文件路径
  2. 读取上次深度扫描与最近 14 天空间采样，生成「与上次相比 +X GB」「最近 N 天涨了 Y GB」
  3. 模型输出结构化清理清单：优先级 P0/P1/P2、每项证据、建议、动作
  4. 卡片打开**独立清理弹窗**（820×760，P0/P1/P2 分组、可勾选/看建议），用户确认 → 点「清理选中」→ 只执行白名单动作：
     - `quarantine_temp`：旧临时文件隔离（可撤销）
     - `quarantine_files`：勾选的大文件隔离（可撤销）
     - `advice`：只给建议，不执行（pagefile/WinSxS/系统目录）
  5. 大额占用/系统项（WSL/Docker 虚拟磁盘、还原点、WinSxS、pagefile/hiberfil、构建缓存等）
     以 P2 `advice` 置顶为「空间去向 · 怎么处理」，每条带最多 3 步具体命令和前提；
     只展示、不自动执行。模型输出若含未转义的 Windows 路径，`repair_json_strings` 会修复后
     再解析，避免整份清单回退。
- 后台每 6 小时记录一次 C 盘已用/空闲到 `logs/disk-history.json`；深度扫描基线写
  `logs/disk-scan-memory.json`。
- 已知限制：深度扫描仍可能因 90 秒/目录或权限截断；AI 必须标注"截断/未定位"，不能猜。

## 13. 空闲磁盘地图（2026-12-04）

> 解决"问了才扫、Users 被截断、只能看到不到 1GB 边角"的问题。设计见
> [`idle-disk-map.md`](idle-disk-map.md)。

- 应用启动后，检测到用户空闲 ≥60s，就在后台以最低线程优先级遍历 C 盘元数据：
  `read_dir` + `symlink_metadata`，不读文件内容、不修改文件、跳过 reparse point。
- 遍历是断点续扫的：`logs/disk-map-state.json` 保存队列和每目录 own_bytes；
  每 30s 一个 burst，用户回来就暂停，完成后生成 `logs/disk-map.json` 并删除 state。
- 快照内容包括：目录累计大小、文件数、最近 7 天写入量、Top 大文件、与上次快照的
  目录增量。用户问"为什么涨了 10G"时，AI 优先读这些增量，而不是现场限时扫描。
- `deep_disk_snapshot_text()` 在快照 ≤12h 时直接使用地图并跳过 6 个 90s 限时扫描；
  地图缺失/过期才退回旧路径，并明确标注"后台地图尚未完成"。
- 清理弹窗顶部新增可展开的「奕舒的后台 C 盘地图」，显示覆盖率、Top 目录、最近增长；
  即使可清理项很少，用户也能看到空间到底去哪了。
- 首次全盘遍历可能需要数十分钟（只在空闲时推进）；两次快照之间默认间隔 12h。
- 实测：dev 强制扫描 30s 后已记录 25,211 个目录、71.3 GB（队列还有 20,211 个），
  后续 burst 持续收敛；部分地图（238.39 GB / 覆盖率 72.6%）已能把
  「c盘这两天就花了10g」在 26 秒内定位到 `AppData/Local/wsl` 虚拟磁盘 8.60 GB、
  Docker 5.49 GB、系统还原点 6.75 GB，并明确区分“近期写入”和“净新增”。
- V1.1 增加 **C 盘搬家**：完整地图生成 workspace/用户目录/开发缓存/target 候选，
  用户在独立窗口勾选后复制校验、搬 D 盘、留 junction、写 manifest 可撤销；
  设计与安全边界见 [`c-drive-migration.md`](c-drive-migration.md)。

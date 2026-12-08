# 陈旧文件识别（Stale Files）SDD

> 2026-12-07 · V1 · 关联：`docs/idle-disk-map.md`、`docs/c-drive-steward.md`
> 目标：找出 C 盘上很久没动过的文件/目录（典型来源：以前下载的安装包、卸载残留的应用目录），
> 接入现有「C 盘管家」清理清单，用户确认后隔离（只移动、可撤销）。

## 1. 背景与目标

现状：
- 空闲磁盘地图（`disk_map.rs`）已按目录记录 bytes / files / 最近 7 天写入，跳过 reparse point；
  但不记录「多久没动过」，无法回答“哪些是陈年旧文件”。
- 清理清单（`cleanup_plan`）由模型基于磁盘快照生成，模型缺少 mtime 证据，只能泛泛建议。
- 大文件扫描只覆盖 5 个用户目录，且不区分新旧。

目标：
1. 磁盘地图 V2 额外记录「目录内最新 mtime」和「大文件 mtime」，复用已有空闲扫描，不新增全盘现扫。
2. 提供确定性查询：按阈值（默认 180 天，可调 30/90/180/365）列出陈旧文件/目录。
3. 陈旧候选进入清理清单：可执行项支持隔离（仅限安全根），其余只给建议。
4. 全程只读地图元数据；不读文件内容；不自动删除。

## 2. 非目标（V1 不做）

- 不做 MFT/USN 实时监听（沿用 12h 全量地图 + 30s idle burst）。
- 不做按文件内容判断（不哈希、不识别文件类型）。
- 不把 Program Files / ProgramData / AppData 里的目录做成“一键隔离”（只给建议，避免破坏应用）。
- 不做目录级隔离（`quarantine_files` 仅支持文件；目录只建议）。
- 不涉及 D 盘/其他卷；桌面/文档/下载搬到 D 后的 junction 属于 reparse，地图天然跳过。

## 3. 数据模型（disk_map V2）

`MAP_VERSION: 1 -> 2`。旧快照/旧 state 版本不匹配会被丢弃，触发一次新的后台全量扫描（可接受）。

```rust
MapNode { own_bytes, files, recent_bytes, newest_secs }   // newest_secs = max(file mtime)
FileEntry { path, bytes, modified }                        // 仅 ≥50MB 的大文件
DirEntry { path, bytes, files, recent_bytes, newest_secs } // 目录聚合：子树内最新 mtime
Snapshot { version: 2, dirs: [DirEntry], files: [FileEntry], ... }
```

聚合规则：
- 扫描时每个文件的 `md.modified()` 转 unix secs；目录节点取「自身文件最大值」。
- `finalize_state` 向上聚合时 bytes/files/recent 求和，`newest_secs` 取 max。
- 0 字节文件/无 mtime 文件不参与 newest 计算。
- 兼容：新增字段全部 `#[serde(default)]`，版本不匹配直接返回 None（不会读到半旧结构）。

## 4. 判定规则

输入：`snapshot`（≤12h 新鲜）、`days`（默认 180，clamp 30..=3650）、`now`。

- cutoff = now - days*86400。
- **陈旧大文件**：`files` 中 `bytes >= 50MB` 且 `modified < cutoff`；按 size 倒序。
- **陈旧目录**：`dirs` 中 `bytes >= 100MB` 且 `newest_secs > 0` 且 `newest_secs < cutoff`；
  按 size 倒序；若某目录的祖先目录已被选中，跳过该目录（保留最浅层，避免同一块重复计数）。
- 排除（不进候选）：
  - `C:/Windows`、`C:/Windows/*`
  - `C:/$Recycle.Bin`、`C:/System Volume Information`
  - `C:/pagefile.sys`、`C:/hiberfil.sys`、`C:/swapfile.sys`
  - 数据根本身与 `quarantine/`、`logs/`、`.yishu-session/`
  - reparse point（地图已跳过）
- 分类：
  - `actionable = true`：位于 `Downloads/Desktop/Documents/Videos/Pictures` 下，且是文件
    （复用 `large_file_roots()` 与 `large_candidates_from_paths()` 的校验）。
  - 其余（Program Files、AppData、ProgramData、用户目录下自建目录等）：`actionable=false`，只建议。
  - 目录候选一律 `actionable=false`（V1 不做目录隔离）。

## 5. 与清理清单集成

1. `deep_disk_snapshot_text()` 在“目录地图”之后追加一段：
   ```
   陈旧文件/目录（≥180 天未修改，Top 10）：
   - C:/Users/.../Downloads/old-installer.exe: 320 MB，最后修改 2025-01-02（可隔离）
   - C:/Users/.../AppData/Local/OldApp: 1.2 GB，最后修改 2024-11-30（仅建议）
   ```
   模型据此生成 P1/P2 条目，路径与数字必须来自证据。
2. `fallback_cleanup_plan()` 追加确定性条目（AI 不可用时也有结果）：
   - 可执行陈旧文件（Top 5）：`action=quarantine_files`，`paths=[...]`，P1。
   - 陈旧目录（Top 5）：`action=advice`，steps 提示“确认是旧应用残留后手动卸载/删除”，P2。
3. 新增 Tauri 命令 `stale_cleanup_plan(days) -> CleanupPlan`：
   - 只读新鲜地图，不调用 AI、不再扫描；无新鲜地图时返回一条 advice 说明“后台地图还在积累”。
   - 清理窗口顶部增加「陈旧天数」选择（30/90/180/365）+「刷新陈旧清单」按钮，调用该命令并渲染。
4. 执行复用现有 `quarantine_files`：Rust 端仍然重新校验路径必须在安全根内，不信任前端。

## 6. 设置

`logs/stale-settings.json`：`{ "days": 180 }`
- 读取时 clamp 30..=3650；文件缺失/损坏用默认 180。
- 命令：`get_stale_settings()` / `set_stale_days(days)`（前端选择后持久化）。
- 该设置只影响“展示/建议阈值”，不影响磁盘地图扫描内容。

## 7. 测试计划（TDD）

单元测试（Rust `cargo test --lib`）：
1. `disk_map`：
   - scan 一个临时目录，`newest_secs` 等于最深/最新文件的 mtime；
   - finalize 后 DirEntry 的 `newest_secs` 向上取 max；
   - `MAP_VERSION` 不匹配的 snapshot/state 返回 None。
2. `stale`：
   - 180 天阈值：179 天不入选、181 天入选；
   - 目录 newest 取子树最大值：子树里有一个新文件 → 整目录不算陈旧；
   - 祖先去重：父目录入选后子目录不重复；
   - 系统目录/页面文件/数据根被排除；
   - `actionable` 只对安全根内文件为 true；AppData/Program Files 为 false；
   - `days` clamp（1 → 30，99999 → 3650）。
3. `steward`：
   - `fallback_cleanup_plan` 包含陈旧文件 P1 与陈旧目录 P2；
   - `stale_cleanup_plan` 无新鲜快照时返回 advice；
   - `quarantine_files` 对安全根外路径仍然拒绝。
4. 前端不做单测（沿用现有窗口手测）：4 档阈值切换、刷新、勾选隔离、撤销。

真机验收：
- 地图 V2 完整扫一轮后，`disk-map.json` 含 `newest_secs`/`modified`；
- 「扫描旧文件」生成的清单包含 ≥1 条陈旧候选，隔离后可在隔离区恢复；
- Program Files/AppData 候选只出现“仅建议”，无隔离按钮。

## 8. 性能与风险

- 地图：每个文件多一次 `md.modified()`（metadata 已在手，几乎零成本）；每节点多 8 字节。
- 查询：内存遍历 ≤3000 个目录 + ≤200 个大文件，毫秒级。
- 版本升级：MAP_VERSION 2 会使旧快照失效，后台会重新积累；期间 `stale_cleanup_plan`
  返回“地图还在积累”，不误导。
- 安全：可执行项仅限 5 个用户目录；其余只读建议；执行端二次校验；隔离可撤销。
- 不把“目录”做成可隔离，避免误把整个项目/应用目录搬走。

## 9. 验收

- [ ] `cargo test --lib` 全绿（新增用例覆盖第 7 节）
- [ ] `deep_disk_snapshot_text` 含陈旧段，AI 清单能引用
- [ ] 清理窗口可切换 30/90/180/365 天并刷新
- [ ] 可执行陈旧文件隔离→撤销闭环真机通过
- [ ] Program Files/AppData 候选只读建议

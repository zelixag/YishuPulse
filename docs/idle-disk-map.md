# 空闲磁盘地图（Idle Disk Map）SDD

> 2026-12-04 · V1 · 目标：让奕舒在用户空闲时就把 C 盘“看透”，用户提问时不再现扫、不再被 90 秒截断。

## 1. 问题

当前 `deep_disk_snapshot_text()` 只在用户提问时触发，每个大目录限时 90 秒。实测
`C:/Users` 只扫到 118 GB（实际约 244 GB），于是 AI 只能给出“不到 1 GB 可清理”的
边角结论，用户看到的仍是 C 盘黑盒。

用户要的不是更快地“现扫”，而是：

- 应用启动后，利用**用户不在电脑前**的时间，提前把目录占用和变化记下来；
- 用户提问时，AI 已经“知根知底”，能直接指出最近增长在哪个目录；
- 扫描只读、低优先级、可暂停/续扫，不影响正常使用。

## 2. 目标与非目标

**目标（V1）**

- 后台维护一份 C 盘目录地图：每个目录的累计大小、文件数、Top 大文件。
- 完成一次全盘遍历后，保存快照并计算与上次快照的目录增量（增长/减少）。
- 用户提问时优先使用新鲜快照；快照新鲜（≤12 小时）时跳过 90 秒限时扫描。
- 清理弹窗展示“后台地图已索引多少、最近增长在哪”，即使可清理项很少也让用户看到空间去向。
- 全程只读元数据，不读文件内容、不修改文件。

**非目标（V1 不做）**

- 不做 MFT/USN 级全盘秒扫（后续 V2 可接 `FSCTL_ENUM_USN_DATA`）。
- 不做重复文件哈希、不做文件内容索引。
- 不做多盘符（先只做 C:）。
- 不做服务/管理员常驻；只在 YishuPulse 进程内运行。

## 3. 数据流

```
启动 60s 后
  └─ 后台线程每 30s 检查一次
       ├─ 用户空闲 < 60s → 继续等
       └─ 空闲 ≥ 60s → 进入 30s 扫描 burst
            ├─ 从 queue 取目录，read_dir 只读元数据
            ├─ 文件：累加 own_bytes / files；≥50MB 记入 large_files
            ├─ 子目录：建节点、入队（跳过 reparse point / 符号链接）
            ├─ 每 500 个目录检查一次是否回到前台，回到前台就暂停
            ├─ burst 结束保存 state（可断点续扫）
            └─ queue 空 → 汇总成 snapshot，写 disk-map.json，删 state
```

用户提问：

```
cleanup_plan / diagnose_disk
  └─ deep_disk_snapshot_text()
       ├─ 有 ≤12h 的完整 snapshot → 用地图摘要，跳过 6 个 90s 目录扫描
       └─ 没有 → 退回现有 90s 限时扫描，并提示“后台地图还在积累”
```

## 4. 数据文件

`logs/disk-map.json`（用户可见快照，小）：

```json
{
  "version": 1,
  "completed_at": 1760000000,
  "started_at": 1759990000,
  "total_bytes": 330000000000,
  "total_files": 1234567,
  "volume_total_gb": 465.5,
  "volume_used_gb": 327.0,
  "volume_free_gb": 138.5,
  "dirs": [{"path": "C:/Users/Administrator/AppData/Local", "bytes": 80000000000, "files": 500000}],
  "files": [{"path": "C:/pagefile.sys", "bytes": 42949672960}],
  "deltas": [{"path": "C:/Users/Administrator/AppData/Local/Temp", "before": 1000000000, "after": 12000000000, "delta": 11000000000}],
  "previous_completed_at": 1759900000,
  "skipped_reparse": 120,
  "permission_errors": 8
}
```

- 只保存 ≥50MB 的目录，控制文件体积。
- `deltas` 只保存 |delta| ≥100MB 的目录，按增长排序。
- 覆盖率 = `total_bytes / (volume_used_gb * 1GB)`；权限不足/系统保留会导致 <100%。

`logs/disk-map-state.json`（扫描进度，可断点续扫，完成后删除）：

```json
{
  "version": 1,
  "started_at": 1760000000,
  "queue": ["C:/Users", "C:/Windows"],
  "nodes": {
    "C:/": {"own_bytes": 43000000000, "files": 3},
    "C:/Users": {"own_bytes": 0, "files": 0}
  },
  "large_files": [{"path": "C:/pagefile.sys", "bytes": 42949672960}],
  "skipped_reparse": 0,
  "permission_errors": 0
}
```

- 节点不存 parent，父路径由字符串去掉最后一段推导；聚合时沿路径向上累加。
- 只保存 `own_bytes/files`，不保存文件清单。
- state 可能到几十 MB；它只在扫描期间存在，完成后删除。

## 5. 空闲与资源约束

- `GetLastInputInfo` + `GetTickCount` 计算空闲秒数；开始阈值 60s，暂停阈值 15s。
- 后台线程 `SetThreadPriority(THREAD_PRIORITY_IDLE)`。
- 每 500 个目录检查一次前台状态；用户回来就保存并退出 burst。
- burst 上限 30s，然后 sleep 10s，避免长时间占 IO。
- 不在前台扫描（用户主动清理）期间主动抢占；两者同时发生时靠空闲判断自然错开。
- 应用退出即停止；不做开机服务。

## 6. 与现有能力的集成

- `steward::deep_disk_snapshot_text()`：新鲜地图优先，缺失时退回限时扫描；
  仍保留临时文件/大文件扫描和 `disk-history.json` 采样。
- `agent::cleanup_plan` / `diagnose_disk`：无需改调用，自动拿到更完整 Evidence。
- 清理弹窗：新增 `disk_map_status` 命令，展示“已索引 X GB / 覆盖率 / 最近增长”。
- 清理清单 prompt 增加：有后台地图时优先用地图判断增长来源。

## 7. 安全与隐私

- 只调用 `read_dir` / `symlink_metadata`，不打开文件、不读内容、不哈希。
- 跳过 reparse point（junction/symlink），避免循环和跨盘重复计数。
- 不跟随 `C:/Users/All Users`、`C:/Documents and Settings` 等兼容链接。
- 地图只写本地 `logs/`；用户提问时才会把 Top 目录/路径作为证据发给模型。
- 不修改、不删除、不移动任何文件。

## 8. TDD 用例

纯函数测试（临时目录）：

1. 目录聚合：嵌套目录 + 根文件，父目录 bytes = 自身文件 + 所有子目录。
2. 队列遍历：`scan_all` 后 queue 为空，所有目录节点被消费。
3. 增量：第二次快照某目录变大，`deltas` 出现正增量；变小出现负增量。
4. 格式：`snapshot_text` 含 Top 目录、覆盖率、最近增长、大文件。
5. 路径归一化：`C:\Users\` → `C:/Users`；父路径推导正确。
6. state 落盘/读取 round-trip（用临时 data root，不碰真实 logs）。

## 9. 已知限制

- 元数据逻辑大小 ≠ 实际磁盘占用（压缩/稀疏/硬链接会偏差）。
- 「最近 7 天写入」按文件 mtime 统计文件大小，只能说明最近被修改过，不等于净新增
  字节；真正的增长量以两次快照的目录增量为准。
- 权限不足的系统目录只能记录错误计数，无法给出大小。
- 单次全盘遍历可能需要数十分钟；只在空闲时推进，首日地图可能不完整。
- 两次完整快照之间（默认 12h）才能计算目录增量；更细的时间分辨率靠后续
  USN journal 或文件系统事件。
- 快照新鲜度 12h；用户问“刚刚涨了”时仍会补充现有临时文件/大文件扫描。

## 10. 验证记录（2026-12-04）

- 后台扫描到 34.4 万目录时，部分地图已索引 238.39 GB / 186 万文件（覆盖率 72.6%）。
- 用这份部分地图回答「c盘这两天就花了10g 是啥原因」：路由到 `cleanup_scan` 后
  **26 秒**返回，定位到 `AppData/Local/wsl` 虚拟磁盘 8.60 GB（近 7 天写入）、
  Docker 数据盘 5.49 GB、系统还原点 6.75 GB；同时明确“这些是 7 天写入量，
  不等于净新增”，安全可回收项只有 65.5 MB Temp + 约 485 MB 重复安装包。
- 对照旧路径：同问题需要 90 秒限时扫描，且 Users 被截断，只能给出“未定位”的结论。
- 清理清单已改为「大额占用建议置顶」：实测根据地图生成 4 条 P2 advice（target 构建缓存
  18.93 GB、WSL/Docker/Claude 虚拟机磁盘约 23.8 GB、star-cloud worktrees 15.76 GB、
  Windows 组件存储与旧还原点 22.69 GB），每条 3 步具体命令；仅建议、不自动执行。

## 5. V2（2026-12-07）：陈旧文件支持

- `MAP_VERSION = 2`：`MapNode`/`DirEntry` 新增 `newest_secs`（子树内最新文件 mtime，聚合取 max），
  `FileEntry` 新增 `modified`（仅 ≥50MB 的大文件）。
- 这些字段只服务于 `stale.rs` 的「很久没动过」判定，扫描逻辑本身不变（仍然 idle-only、只读元数据）。
- 版本不匹配的 `disk-map.json` / `disk-map-state.json` 会被丢弃，后台重新积累；期间
  `stale_cleanup_plan` 会返回“地图还在积累”的 advice，不会给错判。


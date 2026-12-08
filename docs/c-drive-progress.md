# C 盘处理进度：让用户看见「奕舒在干活」

> 2026-12-04 · V1 · 关联：`docs/c-drive-steward.md`、`docs/c-drive-migration.md`
> 用户原话：处理 C 盘时弹窗告诉用户在做什么，不要让用户傻等；进度说个大概就行，
> 核心是让用户感知到在干活、有安全感。

## 1. 问题

「C盘为什么满」一次要经历：收集磁盘证据（有后台地图时快，没有则 6 个目录并行限时扫，
最久约 90 秒）→ 调模型生成清理清单（最久 150 秒）。整段等待里，卡片只有一句静止的
「正在深度扫描…约 1-2 分钟」，用户不知道进展、不知道还要多久，也不知道程序是不是卡死。

「搬到 D 盘」执行 robocopy 时同样只有一句「正在复制并校验…」，大目录要几分钟。

## 2. 目标与非目标

**目标（V1）**

- 清理清单生成：点「C盘为什么满」后立即弹出「C盘清理」窗口，窗口内显示阶段进度、
  大致百分比、已用时间和一句「人话」解说；清单生成完在原地变成清单。
- 搬家复制：搬家窗口在执行搬运时显示当前第几项、正在做什么（分析/复制/校验/删除/建
  junction）、已用时间与解说，不再只有静止的「搬运中…」。
- 解说词由 AI 在任务开始时并行生成一次；模型不可用 / 超时 / 格式错误时回退内置文案，
  进度功能不依赖 AI 可用性。
- 进度是「大致估计」：阶段切换是真实事件，阶段内百分比按时间估算并封顶，不承诺精确。

**非目标（V1）**

- 不做精确字节级进度（不解析 robocopy 输出、不做逐文件计数器）。
- 不做取消按钮；任务仍按原有超时策略结束。
- 不覆盖撤销搬家、隔离临时文件、大文件扫描等短流程。
- 不新增窗口；复用现有 cleanup / migrate 窗口就地展示。

## 3. 数据流

```
卡片「C盘为什么满」
  └─ show_cleanup_progress(question)      # 提前打开清理窗口、清空旧清单
       ├─ 初始化进度状态（阶段 snapshot）
       ├─ 并行线程：AI 生成 5 段解说词 → 写入解说表
       └─ eval __yishuLoadCleanupPlan → 前端进入进度视图并每 500ms 轮询
  └─ cleanup_plan(question)               # 原有命令
       ├─ deep_disk_snapshot_text_with_progress(cb)
       │    └─ cb(DiskStats/DirSizes/Temp/Large/History) → 阶段推进
       ├─ 阶段 ai：调 Claude 生成清单（最久 150s）
       └─ 完成 → 前端拿到清单 → 同窗口渲染
```

```
搬家窗口点「搬到 D 盘」
  └─ move_migration_candidates(sources)
       ├─ 初始化进度（总项数、AI 解说线程）
       ├─ 每项 move_one 回调：Analyzing → Copying → Verifying → Deleting → Junction
       └─ 全部结束 → active=false
  └─ 前端执行期间每 500ms 轮询 get_migration_progress
```

## 4. 阶段与百分比

清理（权重合计 100）：

| stage | 含义 | 权重 | 阶段内估算时长 |
|---|---|---|---|
| snapshot | 读取磁盘概况/目录占用 | 45 | 25s |
| temp | 检查 7 天前临时文件 | 10 | 8s |
| large | 查找 ≥100MB 大文件 | 20 | 12s |
| ai | 模型整理清理清单 | 25 | 40s |

- 阶段内比例 = min(0.9, 已用秒 / 估算秒 × 0.9)，封顶 90%，等真实阶段切换再前进。
- 有 ≤12h 后台地图时 snapshot 几乎是瞬时的，进度会快速跳到 temp——这是真实现象，不做平滑伪装。

搬家（权重合计 100，对「当前这一项」）：Analyzing 5 / Copying 75 / Verifying 10 /
Deleting 5 / Junction 5。总体百分比 = (已完成项 + 当前项阶段内比例) / 总项数。
Copying 阶段同样按时间估算并封顶 90%，靠解说和计时体现「还在动」。

## 5. AI 解说

- 任务开始时起一个独立线程，调一次 Claude（超时 25 秒），提示词要求输出
  `{"stage":"一句 15-40 字的第一人称解说"}` JSON。
- 只接受已知阶段键；超长截断、换行压成空格、未知键丢弃。
- 内置兜底文案必须覆盖全部阶段，AI 失败时用户看到的仍是人话而不是技术术语。
- 解说只描述「正在做什么、不会做什么」，不承诺结果、不编造数字：
  - 清理侧强调「只读扫描，不会改动文件」；
  - 搬家侧强调「复制并校验通过后才会动 C 盘源文件」。
- 人设与 `claude::CLAUDE_SYSTEM_PROMPT` 一致：用「你」，禁止亲昵/亲属称谓。

## 6. 前端

- `cleanup` 与 `migrate` 是两个独立窗口：打开搬家不再隐藏清理窗口，反之亦然，可同时查看。
- `cleanup` 窗口：`get_cleanup_plan` 为 null 时查 `get_cleanup_progress`；
  有任务才展示进度视图，否则保持原来的空状态。进度视图包含阶段清单（已完成打勾）、
  百分比条、解说、已用时间、安全提示。
- `migrate` 窗口：`moveSelected` 期间展示进度面板；结束后恢复结果展示。
- 卡片：文案改为「已打开清理窗口，实时进度在里面」，不再写死「约 1-2 分钟」。

## 7. 数据结构

```rust
CleanupProgress {
  active, stage, stage_index, total_stages, percent,
  narration, elapsed_secs, stage_elapsed_secs, done, error
}
MigrationProgress {
  active, stage, stage_index, total_stages, percent,
  narration, item_index, item_total, item_label, item_bytes,
  elapsed_secs, done, error
}
```

状态使用 `OnceLock<Mutex<...>>` 全局保存；`Instant` 不序列化，读取时计算耗时与百分比。

## 8. 安全红线

- 进度模块只读状态与文案，不接触文件，不改变既有扫描/搬运安全策略。
- 解说文案不得出现「已删除/已清理」等误导性完成态；完成态只由真实结果决定。
- AI 解说失败绝不阻塞主任务；主任务原有 fallback（本地安全清单）保持不变。

## 9. 验收

- [x] Rust 单测：解说解析（代码围栏/未知键/超长/非法 JSON）、阶段百分比单调、
      封顶 90%、开始/完成/失败状态、AI 文案覆盖兜底。
- [x] `cargo test --lib` 全绿（87 passed）。
- [x] `pnpm build` 通过。
- [x] 真机（2026-12-04）：问「C盘为什么满」→ 清理窗口立即弹出，显示阶段进度、
      76% 大致进度与解说（截图 yishu-progress-1）→ 37 秒后在同一窗口原地出清单
      （yishu-progress-2）；日志确认 `narrate: AI 已生成 5 段进度解说`。
- [x] 搬家阶段顺序：`migration::tests::move_one_reports_phases_in_order` 覆盖
      analyzing → copying → verifying → deleting。未真实搬动用户数据（避免动 C 盘
      文件），搬家窗口与清理窗口共用同一套进度组件。

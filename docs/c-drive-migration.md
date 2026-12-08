# C 盘搬家到 D 盘（Migration）SDD

> 2026-12-04 · V1 · 目标：把 C 盘上可搬迁的用户数据/开发缓存安全搬到 D 盘，C 盘尽量只留系统；
> 同时把“新出现的大文件/可搬迁目录”主动告诉用户。

## 1. 用户需求

- C 盘 329 GB 已用、D 盘 931 GB 空闲；用户希望把大量非系统数据搬到 D 盘。
- 不希望只知道“能清 65 MB”，更希望知道“哪些能搬、搬多少、怎么搬”。
- 搬完后原路径仍要能用（IDE、下载工具、构建脚本不因路径变化失效）。

## 2. 范围

**V1 会自动搬（用户勾选确认后）**

只允许以下白名单（均在当前用户目录下）：

- 用户数据目录：`Downloads`、`Desktop`、`Documents`、`Videos`、`Pictures`、`workspace`
- 开发缓存：`.cargo`、`.gradle`、`.m2`、`AppData/Local/pnpm/store`、
  `AppData/Local/npm-cache`、`AppData/Local/pip/cache`
- 项目构建缓存：`YishuPulse/desktop/src-tauri/target`
- 上述用户数据目录内 ≥2GB 的大文件（单文件搬家，不建 junction）

**只建议、不自动搬**

- `AppData/Roaming`、`AppData/Local/Packages`（应用私有数据）
- WSL/Docker 虚拟磁盘（需要 `wsl --shutdown` / Docker Desktop 专用压缩流程）
- `star-cloud/.claude/worktrees`（Git worktree 语义，误搬会破坏仓库）
- `Program Files`、`Windows`、`ProgramData`、pagefile、WinSxS、系统还原点

**不做**

- 不自动搬、不后台批量搬；必须用户在弹窗勾选并确认。
- 不跨盘 junction 系统目录；不移动任何系统目录。
- 不做增量同步/双向同步；搬完就是一次性移动。

## 3. 目的地布局

```
D:\YishuPulse\Moved\
  C\Users\Administrator\workspace\...
  C\Users\Administrator\YishuPulse\desktop\src-tauri\target\...
  manifest.json
```

- 保留源路径（去掉盘符冒号）避免重名。
- 目标已存在则跳过/报错，绝不覆盖。
- 搬目录成功后，在源路径创建 **junction**（`mklink /J`），原路径继续指向 D 盘；搬文件不建 junction。

## 4. 搬运流程（安全第一）

1. 后端重新校验源路径在白名单内、不是 reparse point、目标不存在。
2. 检查 D 盘剩余空间 ≥ 源大小 + 1GB 余量。
3. `robocopy <src> <dst> /E /COPY:DAT /DCOPY:DAT /R:1 /W:1 /XJ`；
   exit code < 8 视为复制成功。
4. 递归校验目标文件数/字节数 ≥ 复制前源统计；不通过则保留源、报告失败，不删除。
5. 写 manifest（status=`copying`），随后安全删源（2026-12-07 起）：
   - 先把源整体改名为 `<name>.yishu-deleting-<ts>-<pid>`（同父目录、同卷、原子）；
     改名失败（目录被占用/权限）立即中止：**源一个文件都不删**，标记 `copied` 并返回原因。
   - 改名成功后建 junction；失败则把源改名回来（回滚），源与 D 副本都保留。
   - manifest 先落盘 `moved + staged_source + delete_state=pending`，再 best-effort 删除 staged；
     删不掉只留 C 盘残留，由启动时/每 6 小时的 `retry_pending_cleanups()` 重试。
   - **禁止**在删源失败后清理 D 副本：2026-12-04 事故正是两次部分删除导致 C/D 同时残缺。
6. junction 失败必须回滚改名（源路径不能丢）；改名回滚也失败时，manifest 记录 staged 位置，
   数据在 D 副本与 staged 目录各有一份。
   若源是 Windows 已知文件夹（下载/桌面/文档/图片/视频），junction 成功后自动调用
   `SHSetKnownFolderPath` 把系统默认路径指向 D；撤销时再指回 C。
7. manifest 更新为 `moved`，记录大小、文件数、时间、junction、staged_source、delete_state。
8. `move_candidates` 有全局运行锁；重复点击/HMR 导致并发调用会直接拒绝。
9. 当前 exe 所在目录（例如开发版的 `target/debug`）不会作为候选，避免边跑边搬自己。
10. 全程无覆盖；失败不删除源；用户可撤销/清理副本。

## 5. 撤销

- 读取 D 盘 manifest，按 source 找到 `moved` 条目。
- 若源是 junction：用 `rmdir` 删除 junction（不会删 D 盘数据）。
- 若源路径已被应用重新创建为真实目录且有内容：拒绝撤销，避免覆盖。
- robocopy 搬回 → 校验 → 删除 D 盘副本 → manifest 标记 `undone`。

## 6. 候选生成

数据源：完整的 `logs/disk-map.json` 快照（目录大小、Top 大文件）。

- 白名单目录大小 ≥1GB 才展示；文件 ≥2GB。
- 目录候选展示：源、目标、大小、风险、理由、是否 junction。
- 文件候选只来自 Downloads/Desktop/Documents/Videos/Pictures。
- 若父目录已作为候选，跳过其内部大文件，避免重复搬运。
- 风险分级：
  - `low`：target、包管理器缓存（可重新生成）
  - `medium`：Downloads/Desktop/Documents/Videos/Pictures（用户数据，需确认）
  - `medium-high`：workspace（项目目录，先保存/关 IDE；junction 保路径）
- 目的地剩余空间、D 盘是否存在在页面顶部展示。

## 7. UI

独立窗口 `migrate`（约 860×780）：

- 顶部：`搬到 D 盘` + D 盘剩余空间 + 安全说明。
- 候选列表：勾选框、名称、大小、源→目标、风险、理由。
- 底部：`搬到 D 盘 (n)`；搬运中禁用并提示“大目录可能需要几分钟”。
- 已搬列表：显示 manifest 条目和「撤销」按钮。
- 入口：托盘「搬到 D 盘…」、卡片说「哪些能搬到D盘 / 把C盘大的移到D盘」。
- 清理弹窗顶部显示一条「发现 N 项可搬到 D 盘，约 X GB」的提示（可选）。

## 8. 主动告知

- 清理弹窗/搬家窗口展示候选，即“分析可以移动的告诉用户”。
- 大文件超过 2GB 且位于用户数据目录时进入候选/建议列表。
- V1 不做系统级 toast/通知（避免新增通知插件依赖）；通过卡片、托盘菜单、弹窗告知。
- 后续 V2 可接 tray balloon / Windows Toast。

## 9. 安全红线

- 只允许白名单；后端二次校验，前端不能传任意路径。
- 不移动 `C:/Windows`、`Program Files`、`ProgramData`、`AppData/Roaming`、`AppData/Local/Packages`。
- 不移动 reparse point；不跟随 junction。
- 复制校验失败绝不删源；目标已存在绝不覆盖。
- 搬目录默认建 junction；用户可感知；撤销可恢复。
- 搬运期间提示关闭 IDE / dev server / Docker；文件锁导致失败时保留源。

## 10. TDD 用例

1. `dest_for_source` 映射：`C:/Users/x/workspace` → `<dest>/C/Users/x/workspace`。
2. `allowed_source`：接受 workspace/Downloads/target；拒绝 C:/Windows、Program Files、AppData/Roaming。
3. 目录搬移：临时源目录 + 临时目标根，搬完源消失、目标内容一致、manifest `moved`。
4. 撤销：搬回后源内容一致、目标删除、manifest `undone`。
5. 校验失败：目标空间不足/源不存在时不动源。
6. 候选过滤：Windows/Program Files 不进候选；父目录候选去重内部文件。
7. manifest round-trip（临时目标根）。

## 11. V1 限制

- 搬运进度见 `docs/c-drive-progress.md`：按项/阶段/计时展示，不做逐文件精确进度。
- 不复制 ACL（`/COPY:DAT`）；文件继承目标盘权限。
- 应用私有数据/WSL/Docker 只建议，不自动搬。
- 浏览器如果自己保存过下载目录，可能仍需在浏览器设置里手动改一次；系统已知文件夹会指向 D。
- junction 在极少数应用里可能被识别为普通目录；可撤销。
- 搬运前请关闭 IDE/dev server/Docker，否则文件锁会导致失败（源保留）。

## 12. 全部建议 + 目标冲突（2026-12-04）

用户反馈两件事：

1. workspace 66GB 没出现在候选里。实际原因是 `D:/YishuPulse/Moved/.../workspace`
   已存在（上次搬迁中断留下的副本），而旧逻辑「目标存在就静默跳过」。
2. 搬家窗口应该把「让 C 盘最小」的**所有建议**列出来，即使不能自动搬。

实现：

- `candidates_from_snapshot` 不再静默跳过目标冲突：
  - manifest 有 `moved/copied` 记录 → 仍交给「已搬」区域处理；
  - 目标存在但无记录 → 候选保留并标记 `blocked`，UI 显示「D 盘已有同名目录…」，
    复选框禁用，避免误搬/覆盖。
- `blocked` 候选提供「继续搬运」：
  - 用户在二次确认后调用 `resume_migration_candidates`；
  - robocopy 把缺失/更新的文件补进已有目标，**不删除 D 盘已有文件**；
  - 补完重新校验文件数/字节数，通过后才删源、建 junction；
  - 目标为 reparse point 或类型不一致时直接拒绝；
  - D 盘空间校验按「源大小 - 目标已有大小」计算。
- `copied` 记录提供「完成搬运」：
  - 对应窗口里的「已搬」条目（复制完成但删源失败）；
  - `complete_migration_entry` 先按 manifest 记录的**原始** size/files 校验 D 盘副本
    （不能对比当前源：源可能已被部分删除，会把双残误判为完整）；
  - 通过后走与首次搬运相同的「改名 → junction（失败回滚）→ 落盘 → 删 staged」流程；
  - 不完整或改名失败时源保留并返回原因。
- `MigrationScan.suggestions` 新增「全部建议」：
  - `system`：pagefile / hiberfil / WinSxS / 回收站 / 系统还原点，给出可执行步骤；
  - `manual`：WSL / Docker / Claude VM 虚拟磁盘、`.claude/worktrees`、Android SDK、
    `.llmwiki` / `.lmstudio` / `.openclaw` / 项目目录 / IDE 扩展，给出手动处理步骤；
  - `keep`：AppData/Local、AppData/Roaming 整体不建议搬，解释原因并指向具体项。
- 建议只读、不执行；按大小倒序，最多 14 条。
- 清理弹窗横幅同步显示「另有 N 项被占用 · M 项建议」。

测试：`blocked_candidate_is_surfaced_when_destination_exists`、
`suggestions_cover_system_manual_and_keep_items`、
`resume_fills_missing_files_and_moves_source`、
`move_refuses_existing_destination_without_resume`。

## 13. 授权执行（2026-12-04）

用户选择：**安全搬运 + 管理员系统项，逐项确认 + UAC**。

### 可自动搬新增

`.llmwiki`、`.lmstudio`、`.openclaw`、`githubpro`、`.cursor/extensions`、
`.vscode/extensions` 加入 `dir_specs`，走同一套 robocopy + 校验 + junction + manifest +
撤销流程；不再重复出现在「全部建议」里。

### 系统项「授权执行」白名单

命令由 `suggestion_actions.rs` 固定模板生成，**模型和前端都不能传任意脚本**：

| operation | 命令 | 提权 | 说明 |
|---|---|---|---|
| `disable_hibernation` | `powercfg /h off` | 是 | 可 `powercfg /h on` 恢复 |
| `cleanup_winsxs` | `DISM /Online /Cleanup-Image /StartComponentCleanup` | 是 | 最长 15 分钟，退出码 3010 视为成功 |
| `clear_recycle_bin` | `Clear-RecycleBin -Force` | 否（当前用户） | **不可恢复** |
| `shrink_shadow_storage` | `vssadmin resize shadowstorage /for=C: /on=C: /maxsize=5%` | 是 | **较旧还原点会被删除** |

- 每个操作写临时 `run.ps1`，结果写 `result.txt`；UAC 取消/系统拒绝返回明确错误。
- 前端逐项二次确认，不可恢复项在确认文案里写明；执行中显示已用秒数，完成后本会话隐藏该项。
- 日志写 `logs/desktop.log`（只记操作 ID 和结果，不记命令输出）。

### 不自动执行

- `pagefile.sys`：大小取决于内存/提交量，且需要重启；硬改可能影响系统稳定性，仍只给步骤。
- Docker Desktop 磁盘位置、Claude VM 镜像、LM Studio 模型目录、Android SDK、`.claude/worktrees`：
  属于应用/仓库托管状态，绕过应用直接搬可能损坏或被覆盖，保留手动引导。
- AppData/Local、AppData/Roaming 整体不搬。

测试：`known_operations_use_fixed_scripts`、`interprets_ok_error_and_missing_result`、
`script_writes_ok_or_error_to_result_file`。真实 UAC 操作不在自动化测试里执行。

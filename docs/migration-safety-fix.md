# 搬家安全性修复（Migration Safety）SDD

> 2026-12-07 · 关联：`docs/c-drive-migration.md`、`CLAUDE.md`（C 盘搬家）
> 事故复盘：2026-12-04 workspace 搬家在「删 C 源」阶段失败，源码与 D 副本被**先后部分删除**，
> 丢失 workspace 下 29 个顶层条目（约 35.4 万文件 / 9 GB），后从 12-03 14:15 卷影副本恢复。
> 本 spec 目标：任何失败都不得破坏「唯一完整副本」，且失败要能定位、能重试。

## 1. 事故时间线（实测）

| 时间 | 事件 |
|---|---|
| 17:45:10 | workspace 复制完成并通过校验（71.3 GB / 3,225,441 文件），manifest 记为 `copying` |
| 17:45–17:46 | `fs::remove_dir_all(source)` 开始删 C 源；按目录顺序删掉 29 个顶层条目后，在 `family-fund-academy` 遇到被 dev server 占用的 esbuild.exe，返回 `os error 32` |
| 17:46–17:47 | 错误分支执行「删除 D 排副本以免重复占用」；`remove_dir_all(dest)` 再次按同样顺序删掉同一批 29 个条目后失败 |
| 17:47:25 | manifest 写入 `status=copied`；C 源与 D 副本**同时缺失同一批文件** |
| 后续 | 从 12-03 14:15 卷影副本恢复（恢复后与 12-03 13:51 磁盘地图逐目录文件数完全一致）；12-03 14:15 之后的改动不可恢复 |

## 2. 根因

1. **删源不是原子操作**：`remove_dir_all` 会边删边在第一个错误处停止（未删完即失败），
   失败前已造成部分删除；代码假设“删失败 = 源没动”。
2. **失败后的兜底再次删除 D 副本**：`move_one` 在源删除失败时尝试清理目标副本，
   把当时唯一完整的 D 副本也部分删掉。
3. **完成校验对比对象错误**：`complete_one` 用「当前源」与目标比较；源被部分删除后，
   目标即使也缺文件，`dest >= source` 仍可能通过，无法发现双侧缺失。
4. **没有预检**：删除前不检查源目录是否被进程占用（cwd / 目录句柄），直接开删。
5. **状态模型不足**：只有 `copying/copied/moved`，无法表达“D 完整、C 正在清理/清理失败待重试”，
   也没有残留清理的入口。

## 3. 目标与非目标

**目标**
- 任意一步失败时，至少保留一份完整数据（优先保留 D 副本）。
- 删源失败不得造成源被部分删除；要么完整保留，要么整体进入“已搬走、C 盘残留待清理”。
- 完成/撤销/清理副本都必须以 manifest 记录的原始 size/files 为基线校验，防止“双残”通过。
- 失败原因可读（错误码 + 占用提示），残留可重试清理。

**非目标**
- 不做进程/句柄枚举来告诉用户“具体是哪个程序占用”（错误码 + 提示关闭 IDE/dev server 即可）。
- 不引入第三方依赖。
- 不改变复制阶段（robocopy + 校验）的语义。
- 不做跨卷/网络路径搬家。

## 4. 方案：先改名、再建 junction、最后后台删

### 4.1 新流程（`move_one` 成功复制并通过校验之后）

```
1) 预检：尝试把 source 原子重命名为 <source>.yishu-deleting-<unix_ts>（同父目录、同卷）
   - 失败（共享冲突/权限）→ 立刻返回错误：
     * 源与 D 副本都完整保留；manifest 记为 copied；不删除任何文件。
2) 原路径已空出 → mklink /J <source> <destination>
   - 失败 → 把 staged 目录改名回 source（回滚），返回错误；D 副本保留。
3) manifest 更新：status=moved，staged_source=Some(<staged>)，delete_state=pending
   （先落盘，保证即使进程随后崩溃，也知道残留位置）
4) 后台/当前线程 best-effort 删除 staged；
   - 成功 → delete_state=done，staged_source=None
   - 失败 → 保持 pending，记录日志；不影响 junction 与数据完整性
```

关键性质：
- 重命名是**原子**的（同卷）；只要 rename 成功，源路径就能立刻建 junction，不再依赖“删掉全部文件”。
- Windows 对目录内仍有打开的句柄（尤其 share_mode 不含 DELETE）可能直接拒绝父目录改名；
  这**正是设计要的**：提前失败，源一个文件都不会删。用户关闭占用程序后重试即可。
  （单测 `locked_file_inside_source_aborts_before_any_delete` 验证：os error 5，两侧完整。）
- staged 目录即使删不掉，也只是 C 盘残留（可重试），D 副本始终完整。

### 4.2 完成流程（`complete_one`，兼容历史 `copied` 记录）

```
1) 基线校验：dest 的 bytes/files 必须 >= manifest 记录的 entry.size_bytes / entry.files
   （不是当前源！）。不满足 → 拒绝并提示“D 盘副本相对原始记录不完整，请先恢复/重新继续搬运”。
2) 再校验源存在且不是 reparse。
3) 走 4.1 的 1)~4)（rename → junction → manifest → 删 staged）。
```

历史 `copied` 记录（无 staged_source）自然兼容：源完整时正常完成；源被部分删除时由第 1 步拦住，
用户可从卷影/备份恢复后再继续。

### 4.3 撤销（undo）

- 现状：删除 junction → 把 D 副本移回源路径。
- 新增：若 manifest 有 `staged_source` 且该目录仍存在，撤销时**不删除**它，只清空字段并在结果里
  提示“C 盘还留有旧目录 <path>，确认后可手动删除”；撤销本身仍以 D 副本为准（D 是权威副本）。
- 若 junction 已存在而 staged 也还在，先删 junction 再恢复，避免 junction 指向自身。

### 4.4 清理副本（`discard_copy`）

- 增加基线校验：源必须存在、非 reparse，且源 bytes/files >= manifest 记录值，才允许删除 D 副本。
- 源不完整时拒绝：“源已不完整，删除 D 副本会丢数据”。

### 4.5 删除 D 副本的分支

- **彻底删除** `move_one` 中“源删除失败 → 清理目标副本”的代码路径。
- 失败时只标记 `copied`，D 副本原样保留；重复副本由用户显式点「清理副本」处理（已存在入口）。

### 4.6 残留重试

- 启动后 + 每 6 小时（与空间采样同线程即可）扫描 manifest 中 `delete_state=pending` 的条目，
  尝试 `remove_dir_all(staged_source)`；成功则更新 manifest 并写日志。
- 只删 staged 路径（必须在同盘、位于源父目录、且 manifest 有记录），不碰 D 副本。

## 5. 数据结构

```rust
pub struct MigrationEntry {
    // 现有字段...
    #[serde(default)] pub staged_source: Option<String>,  // C 盘待清理的改名目录
    #[serde(default)] pub delete_state: DeleteState,      // none|pending|done
    #[serde(default)] pub last_error: Option<String>,     // 最近一次失败原因（可读）
}

#[derive(Default, Serialize, Deserialize, PartialEq)]
pub enum DeleteState { #[default] None, Pending, Done }
```

- 全部 `serde(default)`，旧 manifest 直接可读。
- staged 命名：`<name>.yishu-deleting-<unix_ts>-<pid>`，必须与源同父目录（保证同卷、原子 rename）。
- 与现有 `junction`、`status` 字段兼容；`status=copied` 仍表示“D 完整、C 源还在”。

## 6. 错误文案（面向用户）

- rename 失败：`C 盘源目录正被占用，未做任何删除；请关闭 IDE / dev server / 终端后重试（os error 32）`
- D 副本相对基线不完整：`D 盘副本不完整（原始 N 个文件 / X，当前 M 个文件 / Y）；源已保留，请先恢复或继续搬运`
- junction 失败：`已保留 C 盘源（已回滚改名）；请检查 D 盘路径后重试`
- staged 删除失败：`已搬到 D 盘；C 盘残留 <path> 暂未删掉（不影响使用），稍后会自动重试`

## 7. 测试计划（TDD，先写失败用例）

`migration.rs` 单元测试：
1. **源目录被占用**：用 Win32 `CreateFileW(dir, DELETE, share=0)` 持有源目录 →
   `move_one` 返回错误；断言源文件一个不少、D 副本完整、manifest 无丢失记录。
2. **源内有被占用文件**：持有目录内的文件句柄（share=0）→ rename 直接失败（os error 5），
   断言源与 D 副本完整、无 junction、manifest 记 copied+可读原因。
2b. **残留重试**：构造 staged 目录 + pending 记录，锁定其中文件 → 重试不删；解锁 → 重试清掉并记 done；
    staged 路径不在源父目录时必须拒绝删除。
3. **junction 失败回滚**：注入不可创建的 destination（或模拟 mklink 失败）→ 源恢复原名、内容完整。
4. **完成基线校验**：构造 manifest `files=100`、dest 只有 50 个文件、source 只有 40 个 →
   `complete_one` 必须拒绝，源不动。
5. **双残场景**：dest 与 source 都比 manifest 少 → 拒绝且不删除任何一侧。
6. **失败不删 D**：monkeypatch/构造源删除失败（目录占用）→ 断言 dest 文件数不变。
7. **撤销遇 staged**：manifest 有 staged_source 时 undo 成功、staged 保留并给出提示。
8. **清理副本基线**：源缺文件 → `discard_copy` 拒绝。
9. **残留重试**：pending 条目在锁释放后 `retry_staged_cleanup` 成功，manifest 变 done。

验收：
- [x] `cargo test --lib` 全绿（117 通过；新增用例覆盖第 7 节 1/2/2b/3/4/5/6/7/8/9）
- [x] 现存 manifest（无新字段）可直接读取（`manifest_reads_old_entries_without_new_fields`）
- [ ] 手工：源目录被 Warp 标签占用时点完成搬运 → 源完整、提示可读；关标签后重试成功、
      原路径变成 junction、D 副本可访问
- [ ] 手工：模拟 D 副本缺文件 → 完成搬运被拒绝，源保留

> 实现状态（2026-12-07）：数据模型、staged 改名提交、回滚、基线校验、删除 D 副本分支移除、
> 撤销/清理副本基线、残留后台重试、前端提示均已完成；等待应用重启后做真机手工验收。
> 注：实测「目录内有 share_mode(0) 的打开文件」时，Windows 连父目录 rename 都会拒绝
> （os error 5）——这符合设计预期：提前失败、两侧都不删。

## 8. 实施顺序（每一步测试绿灯再下一步）

1. 数据模型 + `staged_source/delete_state` 与 manifest 读写测试。
2. `rename` 预检 + 回滚（用例 1、3）。
3. junction + manifest 落盘顺序（用例 2）。
4. `complete_one` 基线校验（用例 4、5）。
5. 删除“失败清理 D 副本”分支（用例 6）。
6. `discard_copy` 基线（用例 8）。
7. undo + staged（用例 7）。
8. 残留重试（用例 9）。
9. 前端文案：copied/moved with staged 的展示与提示（复用现有搬家窗口）。

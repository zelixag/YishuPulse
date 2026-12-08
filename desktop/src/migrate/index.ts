import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { createProgressPoller, renderStageSteps } from "../shared/progress";
import "../cleanup/cleanup.css";
import "./migrate.css";

interface MigrationCandidate {
  id: string;
  source: string;
  label: string;
  size_bytes: number;
  kind: string;
  destination: string;
  risk: string;
  reason: string;
  junction: boolean;
  /** 目标已存在等情况下不可勾选；这里给出原因 */
  blocked: string | null;
}

interface MigrationSuggestion {
  id: string;
  label: string;
  source: string;
  size_bytes: number;
  /** system = 系统项；manual = 可手动搬；keep = 不建议搬 */
  kind: string;
  risk: string;
  reason: string;
  steps: string[];
  /** 固定授权操作 ID；为空表示只建议、不自动执行 */
  operation: string;
}

interface MigrationEntry {
  source: string;
  destination: string;
  kind: string;
  size_bytes: number;
  files: number;
  moved_at: number;
  junction: boolean;
  status: string;
  staged_source?: string | null;
  delete_state?: string;
  last_error?: string | null;
}

interface MigrationScan {
  dest_root: string;
  dest_free_gb: number;
  candidates: MigrationCandidate[];
  suggestions: MigrationSuggestion[];
  entries: MigrationEntry[];
}

interface MigrationFailure {
  source: string;
  error: string;
}

interface MigrationMoveResult {
  dest_root: string;
  freed_bytes: number;
  moved: MigrationEntry[];
  failed: MigrationFailure[];
}

interface MigrationProgress {
  active: boolean;
  stage: string;
  stage_index: number;
  total_stages: number;
  percent: number;
  narration: string;
  item_index: number;
  item_total: number;
  item_label: string;
  item_bytes: number;
  elapsed_secs: number;
  done: boolean;
  error: string | null;
}

const MIGRATION_STAGES = [
  "analyzing",
  "copying",
  "verifying",
  "deleting",
  "junction",
  "done",
] as const;
const MIGRATION_STAGE_LABEL: Record<string, string> = {
  analyzing: "分析大小",
  copying: "复制到 D 盘",
  verifying: "核对文件",
  deleting: "清理 C 盘源",
  junction: "建立入口",
  done: "收尾",
};

const SUGGESTION_KIND_LABEL: Record<string, string> = {
  system: "系统项",
  manual: "可手动搬",
  keep: "不建议搬",
};

const SUGGESTION_CONFIRM: Record<string, string> = {
  disable_hibernation:
    "将执行 powercfg /h off 关闭休眠，释放 hiberfil.sys；之后可用 powercfg /h on 恢复。确认授权？",
  cleanup_winsxs:
    "将运行 DISM 清理 WinSxS 旧组件，可能需要几分钟，请不要关机。确认授权？",
  clear_recycle_bin: "将清空回收站，文件不可恢复。确认授权？",
  shrink_shadow_storage:
    "将把系统还原点占用限制到 C 盘 5%，较旧的还原点会被删除且不可恢复。确认授权？",
};

const executedSuggestions = new Set<string>();
let suggestionTimer: number | undefined;

const RISK_LABEL: Record<string, string> = {
  low: "低风险",
  medium: "需确认",
  "medium-high": "谨慎",
};

const win = getCurrentWindow();
let scan: MigrationScan | null = null;
let busy = false;
const selected = new Set<string>();

function formatBytes(value: number): string {
  if (value >= 1_073_741_824) return `${(value / 1_073_741_824).toFixed(2)} GB`;
  if (value >= 1_048_576) return `${(value / 1_048_576).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(value / 1024))} KB`;
}

const shell = document.createElement("div");
shell.className = "cleanup-shell migrate-shell";
shell.innerHTML = `
  <header class="cleanup-head">
    <div>
      <h1>搬到 D 盘</h1>
      <div class="sub" id="migrateSummary">正在分析 C 盘可搬迁的用户数据与开发缓存…</div>
    </div>
    <span class="cleanup-badge">本地分析 · 确认后搬运</span>
  </header>
  <div class="migrate-note">
    只搬当前用户目录下的下载/桌面/文档/视频/图片/workspace 和开发缓存，系统目录不动。
    目录搬完会在原位置留下 junction，IDE 和脚本仍按原路径访问；复制校验通过后才删除源。
    下载/桌面/文档/图片/视频搬完后，会自动把 Windows 系统默认路径指向 D 盘；撤销会指回 C 盘。
    浏览器如果自己保存过下载目录，可能还需要在浏览器设置里改一次。
    大小来自后台地图，硬链接/压缩会有偏差；大目录可能需要几分钟，搬前请关闭 IDE / dev server / Docker。
  </div>
  <section class="cleanup-progress migrate-progress" id="migrateProgress" hidden>
    <div class="progress-top">
      <div class="progress-title" id="migrateProgressTitle">正在搬运…</div>
      <div class="progress-pct" id="migrateProgressPct">0%</div>
    </div>
    <div class="progress-track">
      <div class="progress-fill" id="migrateProgressFill"></div>
    </div>
    <ol class="progress-steps" id="migrateProgressSteps"></ol>
    <div class="progress-narration" id="migrateProgressNarration"></div>
    <div class="progress-meta" id="migrateProgressMeta"></div>
  </section>
  <div id="migrateCandidates"></div>
  <div id="migrateSuggestions"></div>
  <div id="migrateEntries"></div>
  <div class="cleanup-empty" id="migrateEmpty" hidden>
    还没有完整的后台磁盘地图。先在卡片里说「扫描C盘」，等地图完成后再来。
  </div>
  <div class="migrate-result" id="migrateResult" hidden></div>
  <footer class="cleanup-foot">
    <span class="status" id="migrateStatus">请选择要搬的目录</span>
    <div class="cleanup-actions">
      <button id="migrateClose">关闭</button>
      <button id="migrateRun" class="primary" disabled>搬到 D 盘</button>
    </div>
  </footer>
`;
document.body.classList.add("cleanup-body", "migrate-body");
document.body.appendChild(shell);

const summary = document.getElementById("migrateSummary") as HTMLElement;
const progressView = document.getElementById("migrateProgress") as HTMLElement;
const progressTitle = document.getElementById("migrateProgressTitle") as HTMLElement;
const progressPct = document.getElementById("migrateProgressPct") as HTMLElement;
const progressFill = document.getElementById("migrateProgressFill") as HTMLElement;
const progressSteps = document.getElementById("migrateProgressSteps") as HTMLElement;
const progressNarration = document.getElementById("migrateProgressNarration") as HTMLElement;
const progressMeta = document.getElementById("migrateProgressMeta") as HTMLElement;
const candidatesEl = document.getElementById("migrateCandidates") as HTMLElement;
const suggestionsEl = document.getElementById("migrateSuggestions") as HTMLElement;
const entriesEl = document.getElementById("migrateEntries") as HTMLElement;
const emptyEl = document.getElementById("migrateEmpty") as HTMLElement;
const resultEl = document.getElementById("migrateResult") as HTMLElement;
const statusEl = document.getElementById("migrateStatus") as HTMLElement;
const runBtn = document.getElementById("migrateRun") as HTMLButtonElement;
const closeBtn = document.getElementById("migrateClose") as HTMLButtonElement;

function selectedBytes(): number {
  if (!scan) return 0;
  let total = 0;
  for (const candidate of scan.candidates) {
    if (selected.has(candidate.source)) total += candidate.size_bytes;
  }
  return total;
}

function updateFooter(): void {
  const count = selected.size;
  runBtn.disabled = busy || count === 0;
  runBtn.textContent = busy
    ? "搬运中…"
    : count > 0
      ? `搬到 D 盘 (${count} · ${formatBytes(selectedBytes())})`
      : "搬到 D 盘";
  if (!busy) {
    statusEl.textContent =
      count > 0
        ? `已选 ${count} 项，约 ${formatBytes(selectedBytes())}`
        : "请选择要搬的目录";
  }
}

function riskClass(risk: string): string {
  if (risk === "low") return "risk-low";
  if (risk === "medium-high") return "risk-high";
  return "risk-mid";
}

function renderCandidates(): void {
  candidatesEl.replaceChildren();
  if (!scan) return;
  if (scan.candidates.length === 0) {
    const empty = document.createElement("div");
    empty.className = "migrate-empty";
    empty.textContent =
      scan.suggestions.length > 0
        ? "没有可自动搬的项；下面「全部建议」里有手动处理方案。"
        : "没有发现超过 1GB 的可搬迁目录或超过 2GB 的大文件。";
    candidatesEl.appendChild(empty);
    return;
  }

  const group = document.createElement("section");
  group.className = "cleanup-group";
  const title = document.createElement("div");
  title.className = "cleanup-group-title";
  title.innerHTML = `<span class="tag">候选</span>可以搬到 ${scan.dest_root}`;
  group.appendChild(title);

  for (const item of scan.candidates) {
    const row = document.createElement("label");
    row.className = "migrate-item";
    if (item.blocked) row.classList.add("blocked");

    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.value = item.source;
    checkbox.disabled = busy || Boolean(item.blocked);
    checkbox.addEventListener("change", () => {
      if (checkbox.checked) selected.add(item.source);
      else selected.delete(item.source);
      updateFooter();
    });

    const main = document.createElement("div");
    main.className = "migrate-main";
    const line = document.createElement("div");
    line.className = "migrate-line";
    const name = document.createElement("span");
    name.className = "migrate-name";
    name.textContent = item.label;
    const size = document.createElement("span");
    size.className = "migrate-size";
    size.textContent = formatBytes(item.size_bytes);
    const risk = document.createElement("span");
    risk.className = `migrate-risk ${riskClass(item.risk)}`;
    risk.textContent = RISK_LABEL[item.risk] || item.risk;
    const kind = document.createElement("span");
    kind.className = "migrate-kind";
    kind.textContent = item.kind === "dir" ? (item.junction ? "目录 · 留 junction" : "目录") : "单文件";
    line.append(name, kind, size, risk);

    const paths = document.createElement("div");
    paths.className = "migrate-paths";
    paths.textContent = `${item.source}  →  ${item.destination}`;
    const reason = document.createElement("div");
    reason.className = "migrate-reason";
    reason.textContent = item.reason;

    main.append(line, paths, reason);
    if (item.blocked) {
      const blocked = document.createElement("div");
      blocked.className = "migrate-blocked";
      blocked.textContent = `⚠ ${item.blocked}`;
      main.appendChild(blocked);
      const resume = document.createElement("button");
      resume.className = "migrate-resume";
      resume.textContent = "继续搬运";
      resume.disabled = busy;
      resume.addEventListener("click", (event) => {
        event.preventDefault();
        event.stopPropagation();
        void resumeCandidate(item);
      });
      main.appendChild(resume);
    }
    row.append(checkbox, main);
    group.appendChild(row);
  }
  candidatesEl.appendChild(group);
}

function renderSuggestions(): void {
  suggestionsEl.replaceChildren();
  if (!scan || scan.suggestions.length === 0) return;

  const group = document.createElement("section");
  group.className = "cleanup-group";
  const title = document.createElement("div");
  title.className = "cleanup-group-title";
  title.innerHTML = `<span class="tag">建议</span>全部建议 · 让 C 盘更小`;
  group.appendChild(title);
  const note = document.createElement("div");
  note.className = "advice-note";
  note.textContent =
    "以下是建议，不会自动执行。带「授权执行」的项会用固定安全命令，需要管理员时会弹一次 UAC；其余项按步骤手动处理。";
  group.appendChild(note);

  for (const item of scan.suggestions.filter(
    (suggestion) => !executedSuggestions.has(suggestion.id),
  )) {
    const row = document.createElement("div");
    row.className = "migrate-suggestion";
    const line = document.createElement("div");
    line.className = "migrate-line";
    const name = document.createElement("span");
    name.className = "migrate-name";
    name.textContent = item.label;
    const kind = document.createElement("span");
    kind.className = `migrate-kind suggestion-kind ${item.kind}`;
    kind.textContent = SUGGESTION_KIND_LABEL[item.kind] || item.kind;
    const size = document.createElement("span");
    size.className = "migrate-size";
    size.textContent = formatBytes(item.size_bytes);
    line.append(name, kind, size);

    const paths = document.createElement("div");
    paths.className = "migrate-paths";
    paths.textContent = item.source;
    const reason = document.createElement("div");
    reason.className = "migrate-reason";
    reason.textContent = item.reason;
    row.append(line, paths, reason);

    if (item.steps.length > 0) {
      const steps = document.createElement("ol");
      steps.className = "cleanup-steps";
      for (const text of item.steps) {
        const step = document.createElement("li");
        step.textContent = text;
        steps.appendChild(step);
      }
      row.appendChild(steps);
    }

    if (item.operation) {
      const run = document.createElement("button");
      run.className = "migrate-resume";
      run.textContent = "授权执行";
      run.disabled = busy;
      run.addEventListener("click", () => void runSuggestion(item));
      row.appendChild(run);
    }
    group.appendChild(row);
  }
  suggestionsEl.appendChild(group);
}

async function runSuggestion(item: MigrationSuggestion): Promise<void> {
  if (busy || !item.operation) return;
  const confirmText =
    SUGGESTION_CONFIRM[item.operation] || `确认执行「${item.label}」？`;
  if (
    !window.confirm(
      `${confirmText}\n\n${item.label} · ${formatBytes(item.size_bytes)}`,
    )
  ) {
    return;
  }

  busy = true;
  resultEl.hidden = true;
  updateFooter();
  const started = Date.now();
  statusEl.textContent = `正在执行：${item.label}…（可能需要几分钟，请不要关机）`;
  if (suggestionTimer !== undefined) window.clearInterval(suggestionTimer);
  suggestionTimer = window.setInterval(() => {
    const seconds = Math.round((Date.now() - started) / 1000);
    statusEl.textContent = `正在执行：${item.label}… 已用 ${seconds} 秒，请不要关机`;
  }, 1000);

  try {
    const message = await invoke<string>("run_migration_suggestion", {
      operation: item.operation,
    });
    executedSuggestions.add(item.id);
    resultEl.hidden = false;
    resultEl.textContent = message;
    statusEl.textContent = "执行完成";
  } catch (e) {
    resultEl.hidden = false;
    resultEl.textContent = `执行失败：${e}`;
    statusEl.textContent = "执行失败";
  } finally {
    if (suggestionTimer !== undefined) {
      window.clearInterval(suggestionTimer);
      suggestionTimer = undefined;
    }
    busy = false;
    await load();
  }
}

function renderEntries(): void {
  entriesEl.replaceChildren();
  if (!scan || scan.entries.length === 0) return;
  const group = document.createElement("section");
  group.className = "cleanup-group";
  const title = document.createElement("div");
  title.className = "cleanup-group-title";
  title.innerHTML = `<span class="tag">已搬</span>可以撤销的搬家记录`;
  group.appendChild(title);

  for (const entry of scan.entries) {
    const row = document.createElement("div");
    row.className = "migrate-entry";
    const main = document.createElement("div");
    main.className = "migrate-main";
    const line = document.createElement("div");
    line.className = "migrate-line";
    const name = document.createElement("span");
    name.className = "migrate-name";
    name.textContent = entry.source;
    const size = document.createElement("span");
    size.className = "migrate-size";
    size.textContent = formatBytes(entry.size_bytes);
    line.append(name, size);
    const paths = document.createElement("div");
    paths.className = "migrate-paths";
    paths.textContent = `→ ${entry.destination}`;
    if (entry.status === "copied") {
      const note = document.createElement("div");
      note.className = "migrate-reason";
      note.textContent =
        entry.last_error ||
        "D 盘副本已校验完整，但删除 C 盘源失败：源已保留。关闭占用程序后可点「完成搬运」。";
      main.append(line, paths, note);
    } else if (entry.status === "moved" && entry.delete_state === "pending") {
      const note = document.createElement("div");
      note.className = "migrate-reason";
      note.textContent =
        `已搬到 D 盘；C 盘残留 ${entry.staged_source ?? "旧目录"} 暂未删除（不影响原路径使用，奕舒会自动重试清理）。`;
      main.append(line, paths, note);
    } else {
      main.append(line, paths);
    }

    const actions = document.createElement("div");
    actions.className = "migrate-actions";
    if (entry.status === "copied") {
      const complete = document.createElement("button");
      complete.className = "migrate-undo";
      complete.textContent = "完成搬运";
      complete.disabled = busy;
      complete.addEventListener("click", () => void completeEntry(entry.source));
      actions.appendChild(complete);
    }
    const undo = document.createElement("button");
    undo.className = "migrate-undo";
    undo.textContent = entry.status === "copied" ? "清理副本" : "撤销";
    undo.disabled = busy;
    undo.addEventListener("click", () => {
      if (entry.status === "copied") void discardCopy(entry.source);
      else void undoEntry(entry.source);
    });
    actions.appendChild(undo);
    row.append(main, actions);
    group.appendChild(row);
  }
  entriesEl.appendChild(group);
}

async function completeEntry(source: string): Promise<void> {
  if (busy) return;
  const ok = window.confirm(
    `确认完成搬运 ${source}？\n\n` +
      "会先按原始记录校验 D 盘副本，再把 C 盘源整体改名并建立 junction；\n" +
      "改名失败时不会删除任何文件（源和 D 副本都会保留）。\n" +
      "请先关闭 IDE / dev server / 正在使用该目录的程序。",
  );
  if (!ok) return;
  busy = true;
  resultEl.hidden = true;
  updateFooter();
  statusEl.textContent = "正在完成搬运（校验 D 盘副本 → 安全删源 → 建 junction）…";
  try {
    await invoke("complete_migration_entry", { source });
    resultEl.hidden = false;
    resultEl.textContent = "搬运已完成：C 盘源已删除，原路径已建立 junction。";
    statusEl.textContent = "搬运完成";
  } catch (e) {
    resultEl.hidden = false;
    resultEl.textContent = `完成失败：${e}`;
    statusEl.textContent = "完成失败";
  } finally {
    busy = false;
    await load();
  }
}

async function discardCopy(source: string): Promise<void> {
  if (busy) return;
  if (!window.confirm(`确认清理 D 盘上 ${source} 的重复副本？C 盘源会保留。`)) return;
  busy = true;
  updateFooter();
  statusEl.textContent = "正在清理 D 盘副本…";
  try {
    await invoke("discard_migration_copy", { source });
    resultEl.hidden = false;
    resultEl.textContent = "已清理 D 盘重复副本，C 盘源保留。";
  } catch (e) {
    resultEl.hidden = false;
    resultEl.textContent = `清理副本失败：${e}`;
  } finally {
    busy = false;
    await load();
  }
}

function render(): void {
  if (!scan) return;
  const movable = scan.candidates.filter((item) => !item.blocked);
  const movableBytes = movable.reduce((sum, item) => sum + item.size_bytes, 0);
  const suggestionCount = scan.suggestions.filter(
    (item) => !executedSuggestions.has(item.id),
  ).length;
  summary.textContent =
    `D 盘剩余 ${scan.dest_free_gb.toFixed(1)} GB · 可自动搬 ${movable.length} 项，合计 ${formatBytes(
      movableBytes,
    )}` +
    (suggestionCount > 0 ? ` · 另有 ${suggestionCount} 项建议见下方` : "");
  emptyEl.hidden =
    scan.candidates.length > 0 ||
    scan.entries.length > 0 ||
    suggestionCount > 0;
  renderCandidates();
  renderSuggestions();
  renderEntries();
  updateFooter();
}

async function load(): Promise<void> {
  if (busy) return;
  try {
    scan = await invoke<MigrationScan>("migration_candidates");
    for (const source of [...selected]) {
      if (!scan.candidates.some((item) => item.source === source && !item.blocked)) {
        selected.delete(source);
      }
    }
    render();
  } catch (e) {
    summary.textContent = `分析失败：${e}`;
    emptyEl.hidden = false;
  }
}

const progressPoller = createProgressPoller(async () => {
  const progress = await invoke<MigrationProgress>("get_migration_progress");
  if (progress.active || progress.done || progress.error) {
    renderProgress(progress);
  }
  // 任务尚未开始时也继续等；done / error 才停。
  return progress.active || (!progress.done && !progress.error);
});

function startProgressPolling(): void {
  progressPoller.start();
}

function stopProgressPolling(): void {
  progressPoller.stop();
}

function renderProgress(progress: MigrationProgress): void {
  progressView.hidden = false;
  renderStageSteps(progressSteps, MIGRATION_STAGES, MIGRATION_STAGE_LABEL, progress);

  const percent = Math.max(0, Math.min(100, Math.round(progress.percent)));
  progressPct.textContent = `${percent}%`;
  progressFill.style.width = `${percent}%`;
  progressFill.classList.toggle(
    "stepping",
    progress.active && progress.stage === "copying",
  );

  if (progress.error) {
    progressTitle.textContent = "搬运遇到问题";
    progressNarration.textContent = progress.error;
    progressNarration.classList.add("error");
  } else if (progress.done) {
    progressTitle.textContent = "搬运完成";
    progressNarration.textContent = progress.narration || "搬运完成。";
    progressNarration.classList.remove("error");
  } else {
    const label = MIGRATION_STAGE_LABEL[progress.stage] || "处理";
    progressTitle.textContent = `正在${label}…`;
    progressNarration.textContent = progress.narration || "正在搬运，请稍等…";
    progressNarration.classList.remove("error");
  }

  const name = progress.item_label.split(/[\\/]/).filter(Boolean).pop() || "";
  const itemText =
    progress.item_total > 0
      ? `第 ${progress.item_index}/${progress.item_total} 项${name ? ` · ${name}` : ""}`
      : "";
  progressMeta.textContent = [
    itemText,
    `已用 ${progress.elapsed_secs} 秒`,
    "进度为大致估计",
  ]
    .filter(Boolean)
    .join(" · ");
}

async function runMove(sources: string[], resume: boolean): Promise<void> {
  if (!scan || busy || sources.length === 0) return;
  busy = true;
  resultEl.hidden = true;
  updateFooter();
  startProgressPolling();
  statusEl.textContent = resume
    ? "正在继续搬运并校验，请勿关机…"
    : "正在复制并校验，大目录可能几分钟，请勿关机…";
  try {
    const result = await invoke<MigrationMoveResult>(
      resume ? "resume_migration_candidates" : "move_migration_candidates",
      { sources },
    );
    selected.clear();
    resultEl.hidden = false;
    resultEl.textContent =
      `已搬 ${result.moved.length} 项，释放 C 盘约 ${formatBytes(result.freed_bytes)}。` +
      (result.failed.length
        ? ` ${result.failed.length} 项失败：${result.failed
            .map((item) => `${item.source}（${item.error}）`)
            .join("；")}`
        : "");
    statusEl.textContent = "搬运完成";
  } catch (e) {
    resultEl.hidden = false;
    resultEl.textContent = `搬运失败：${e}`;
    statusEl.textContent = "搬运失败";
  } finally {
    stopProgressPolling();
    progressView.hidden = true;
    busy = false;
    await load();
  }
}

async function moveSelected(): Promise<void> {
  if (!scan || busy || selected.size === 0) return;
  const paths = [...selected];
  const total = selectedBytes();
  const ok = window.confirm(
    `确认把 ${paths.length} 项（约 ${formatBytes(total)}）搬到 D 盘？\n\n` +
      "复制并校验成功后才删除 C 盘源文件；目录会在原路径留下 junction。\n" +
      "大目录可能需要几分钟，请关闭 IDE / dev server / Docker。",
  );
  if (!ok) return;
  await runMove(paths, false);
}

async function resumeCandidate(item: MigrationCandidate): Promise<void> {
  if (busy) return;
  const ok = window.confirm(
    `确认继续搬运 ${item.source}？\n\n` +
      "D 盘已有同名目录，我会把缺失/更新的文件继续复制进去，不会删除 D 盘已有文件。\n" +
      "复制并校验完整后才删除 C 盘源并建立 junction。建议先关闭 IDE / dev server。",
  );
  if (!ok) return;
  await runMove([item.source], true);
}

async function undoEntry(source: string): Promise<void> {
  if (busy) return;
  if (!window.confirm(`确认把 ${source} 从 D 盘搬回 C 盘？`)) return;
  busy = true;
  updateFooter();
  statusEl.textContent = "正在搬回并校验…";
  try {
    await invoke("undo_migration_move", { source });
    resultEl.hidden = false;
    resultEl.textContent = "已撤销，数据已搬回 C 盘。";
  } catch (e) {
    resultEl.hidden = false;
    resultEl.textContent = `撤销失败：${e}`;
  } finally {
    busy = false;
    await load();
  }
}

runBtn.addEventListener("click", () => void moveSelected());
closeBtn.addEventListener("click", () => void win.hide());
window.addEventListener("keydown", (event) => {
  if (event.key === "Escape") void win.hide();
});

// Rust 打开窗口后会调用它
(window as unknown as { __yishuLoadMigration?: () => void }).__yishuLoadMigration =
  () => void load();

void load();

export function renderMigration(): void {}

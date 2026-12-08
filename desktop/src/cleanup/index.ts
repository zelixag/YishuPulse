import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { createProgressPoller, renderStageSteps } from "../shared/progress";
import "./cleanup.css";

interface CleanupItem {
  id: string;
  priority: string;
  title: string;
  size_bytes: number;
  evidence: string;
  advice: string;
  action: string;
  paths: string[];
  steps: string[];
}

interface CleanupPlan {
  summary: string;
  items: CleanupItem[];
}

interface StewardPlan {
  summary: string;
  candidates: unknown[];
}

interface StewardResult {
  summary: string;
}

interface DiskMapStatus {
  ready: boolean;
  scanning: boolean;
  partial: boolean;
  text: string;
  updated_at: number;
  coverage_pct: number;
}

interface MigrationSummary {
  count: number;
  total_bytes: number;
  dest_free_gb: number;
  blocked_count: number;
  suggestion_count: number;
}

interface CleanupProgress {
  active: boolean;
  stage: string;
  stage_index: number;
  total_stages: number;
  percent: number;
  narration: string;
  elapsed_secs: number;
  stage_elapsed_secs: number;
  done: boolean;
  error: string | null;
}

const CLEANUP_STAGES = ["snapshot", "temp", "large", "ai", "done"] as const;
const CLEANUP_STAGE_LABEL: Record<string, string> = {
  snapshot: "读取磁盘概况",
  temp: "检查临时文件",
  large: "查找大文件",
  ai: "整理清理清单",
  done: "收尾",
};

const PRIORITY_LABEL: Record<string, string> = {
  P0: "安全可撤销",
  P1: "需要你确认",
  P2: "仅建议",
};

const win = getCurrentWindow();
let plan: CleanupPlan | null = null;
const selected = new Set<string>();

function formatBytes(value: number): string {
  if (value >= 1_073_741_824) return `${(value / 1_073_741_824).toFixed(2)} GB`;
  if (value >= 1_048_576) return `${(value / 1_048_576).toFixed(1)} MB`;
  return `${Math.max(1, Math.round(value / 1024))} KB`;
}

const shell = document.createElement("div");
shell.className = "cleanup-shell";
shell.innerHTML = `
  <header class="cleanup-head">
    <div>
      <h1>C盘清理清单</h1>
      <div class="sub" id="summary">正在读取扫描结果…</div>
    </div>
    <span class="cleanup-badge">AI 诊断 · 只读扫描</span>
  </header>
  <section class="stale-bar">
    <span>很久没动过的文件：≥</span>
    <select id="staleDays">
      <option value="30">30 天</option>
      <option value="90">90 天</option>
      <option value="180">180 天</option>
      <option value="365">365 天</option>
    </select>
    <button id="staleScan">扫描旧文件</button>
    <span class="stale-hint" id="staleHint">基于后台 C 盘地图，不重新全盘扫描</span>
  </section>
  <section class="cleanup-progress" id="progressView" hidden>
    <div class="progress-top">
      <div class="progress-title" id="progressTitle">正在处理…</div>
      <div class="progress-pct" id="progressPct">0%</div>
    </div>
    <div class="progress-track">
      <div class="progress-fill" id="progressFill"></div>
    </div>
    <ol class="progress-steps" id="progressSteps"></ol>
    <div class="progress-narration" id="progressNarration"></div>
    <div class="progress-meta" id="progressMeta"></div>
  </section>
  <details class="map-box" id="mapBox" hidden>
    <summary id="mapSummary">奕舒的后台 C 盘地图</summary>
    <pre id="mapText"></pre>
  </details>
  <div class="migration-banner" id="migrationBanner" hidden>
    <span id="migrationText"></span>
    <button id="migrationOpen">打开搬家</button>
  </div>
  <div id="groups"></div>
  <div class="cleanup-empty" id="empty" hidden>还没有扫描结果。回到卡片说「C盘为什么满」即可生成。</div>
  <div class="cleanup-result" id="result" hidden></div>
  <footer class="cleanup-foot">
    <span class="status" id="status">请选择要清理的项目</span>
    <div class="cleanup-actions">
      <button id="closeBtn">关闭</button>
      <button id="runBtn" class="primary" disabled>清理选中</button>
    </div>
  </footer>
`;
document.body.classList.add("cleanup-body");
document.body.appendChild(shell);

const groups = document.getElementById("groups") as HTMLElement;
const summary = document.getElementById("summary") as HTMLElement;
const progressView = document.getElementById("progressView") as HTMLElement;
const progressTitle = document.getElementById("progressTitle") as HTMLElement;
const progressPct = document.getElementById("progressPct") as HTMLElement;
const progressFill = document.getElementById("progressFill") as HTMLElement;
const progressSteps = document.getElementById("progressSteps") as HTMLElement;
const progressNarration = document.getElementById("progressNarration") as HTMLElement;
const progressMeta = document.getElementById("progressMeta") as HTMLElement;
const mapBox = document.getElementById("mapBox") as HTMLDetailsElement;
const mapSummary = document.getElementById("mapSummary") as HTMLElement;
const mapText = document.getElementById("mapText") as HTMLElement;
const migrationBanner = document.getElementById("migrationBanner") as HTMLElement;
const migrationText = document.getElementById("migrationText") as HTMLElement;
const migrationOpen = document.getElementById("migrationOpen") as HTMLButtonElement;
const empty = document.getElementById("empty") as HTMLElement;
const result = document.getElementById("result") as HTMLElement;
const status = document.getElementById("status") as HTMLElement;
const runBtn = document.getElementById("runBtn") as HTMLButtonElement;
const closeBtn = document.getElementById("closeBtn") as HTMLButtonElement;
const staleDays = document.getElementById("staleDays") as HTMLSelectElement;
const staleScan = document.getElementById("staleScan") as HTMLButtonElement;
const staleHint = document.getElementById("staleHint") as HTMLElement;

function updateFooter(): void {
  const count = selected.size;
  runBtn.disabled = count === 0;
  runBtn.textContent = count > 0 ? `清理选中 (${count})` : "清理选中";
  status.textContent = count > 0 ? `已选 ${count} 项，点击「清理选中」执行` : "请选择要清理的项目";
}

function makeItemRow(item: CleanupItem, selectable: boolean): HTMLDivElement {
  const row = document.createElement("div");
  row.className = "cleanup-item";

  if (item.action === "advice") {
    const only = document.createElement("div");
    only.className = "only";
    only.textContent = "仅建议";
    row.appendChild(only);
  } else if (selectable) {
    const checkbox = document.createElement("input");
    checkbox.type = "checkbox";
    checkbox.value = item.id;
    checkbox.addEventListener("change", () => {
      if (checkbox.checked) selected.add(item.id);
      else selected.delete(item.id);
      updateFooter();
    });
    row.appendChild(checkbox);
  }

  const main = document.createElement("div");
  main.className = "cleanup-main";
  const line = document.createElement("div");
  line.className = "cleanup-line";
  const pri = document.createElement("span");
  pri.className = `cleanup-pri ${item.priority.toLowerCase()}`;
  pri.textContent = item.priority;
  const name = document.createElement("span");
  name.className = "cleanup-title";
  name.textContent = item.title;
  line.append(pri, name);
  if (item.size_bytes > 0) {
    const size = document.createElement("span");
    size.className = "cleanup-size";
    size.textContent = formatBytes(item.size_bytes);
    line.appendChild(size);
  }
  const advice = document.createElement("div");
  advice.className = "cleanup-advice";
  advice.textContent = item.advice;
  main.append(line, advice);

  if (item.action === "advice" && item.steps.length > 0) {
    const steps = document.createElement("ol");
    steps.className = "cleanup-steps";
    for (const text of item.steps) {
      const step = document.createElement("li");
      step.textContent = text;
      steps.appendChild(step);
    }
    main.appendChild(steps);
  }

  const evidence = document.createElement("div");
  evidence.className = "cleanup-evidence";
  evidence.textContent = item.evidence;
  main.appendChild(evidence);
  row.appendChild(main);
  return row;
}

const progressPoller = createProgressPoller(async () => {
  const loaded = await invoke<CleanupPlan | null>("get_cleanup_plan");
  if (loaded) {
    plan = loaded;
    renderPlan();
    return false;
  }
  const progress = await invoke<CleanupProgress>("get_cleanup_progress");
  if (!progress.active && !progress.done && !progress.error) {
    // 任务还没开始或已经复位：保持原来的空状态
    progressView.hidden = true;
    return false;
  }
  renderProgress(progress);
  return !progress.error;
});

function startProgressPolling(): void {
  progressPoller.start();
}

function stopProgressPolling(): void {
  progressPoller.stop();
}

function renderProgress(progress: CleanupProgress): void {
  progressView.hidden = false;
  empty.hidden = true;
  mapBox.open = false;

  renderStageSteps(progressSteps, CLEANUP_STAGES, CLEANUP_STAGE_LABEL, progress);

  const percent = Math.max(0, Math.min(100, Math.round(progress.percent)));
  progressPct.textContent = `${percent}%`;
  progressFill.style.width = `${percent}%`;
  progressFill.classList.toggle("stepping", progress.active && progress.stage === "ai");

  if (progress.error) {
    progressTitle.textContent = "处理遇到问题";
    progressNarration.textContent = progress.error;
    progressNarration.classList.add("error");
    status.textContent = "处理失败";
  } else if (progress.done) {
    progressTitle.textContent = "清单已生成，正在打开…";
    progressNarration.textContent = progress.narration || "清单马上就好。";
    progressNarration.classList.remove("error");
    status.textContent = "清单已生成";
  } else {
    const label = CLEANUP_STAGE_LABEL[progress.stage] || "处理";
    progressTitle.textContent = `正在${label}…`;
    progressNarration.textContent = progress.narration || "正在处理，请稍等…";
    progressNarration.classList.remove("error");
    status.textContent = "正在扫描，完成后可以勾选要清理的项目";
  }

  progressMeta.textContent = progress.active || progress.done
    ? `已用 ${progress.elapsed_secs} 秒 · 只读扫描，不会改动你的文件 · 进度为大致估计`
    : "";
}

function renderPlan(): void {
  progressView.hidden = true;
  stopProgressPolling();
  groups.replaceChildren();
  result.hidden = true;
  selected.clear();
  updateFooter();

  if (!plan || plan.items.length === 0) {
    summary.textContent = plan?.summary || "还没有扫描结果。";
    empty.hidden = false;
    return;
  }

  summary.textContent = plan.summary;
  empty.hidden = true;

  // 大额占用/系统项的建议置顶：这些往往才是空间大头，但不在可自动清理的白名单内。
  const adviceItems = plan.items.filter((item) => item.action === "advice");
  if (adviceItems.length > 0) {
    const adviceGroup = document.createElement("section");
    adviceGroup.className = "cleanup-group advice-group";
    const adviceTitle = document.createElement("div");
    adviceTitle.className = "cleanup-group-title";
    adviceTitle.innerHTML = `<span class="tag">建议</span>空间去向 · 怎么处理`;
    adviceGroup.appendChild(adviceTitle);
    const note = document.createElement("div");
    note.className = "advice-note";
    note.textContent =
      "以下仅为建议，奕舒不会自动执行。diskpart / vssadmin / DISM / powercfg 通常需要管理员权限；docker prune 会删除未使用的镜像、容器和卷。执行前请先确认影响。";
    adviceGroup.appendChild(note);
    for (const item of adviceItems) {
      adviceGroup.appendChild(makeItemRow(item, false));
    }
    groups.appendChild(adviceGroup);
    mapBox.open = false;
  }

  const adviceIds = new Set(adviceItems.map((item) => item.id));
  const order = ["P0", "P1", "P2"];
  for (const priority of order) {
    const items = plan.items.filter(
      (item) => item.priority === priority && !adviceIds.has(item.id),
    );
    if (items.length === 0) continue;

    const group = document.createElement("section");
    group.className = "cleanup-group";
    const title = document.createElement("div");
    title.className = "cleanup-group-title";
    title.innerHTML = `<span class="tag">${priority}</span>${PRIORITY_LABEL[priority] || priority}`;
    group.appendChild(title);

    for (const item of items) {
      group.appendChild(makeItemRow(item, true));
    }
    groups.appendChild(group);
  }
}

async function runSelected(): Promise<void> {
  if (!plan || selected.size === 0) return;
  const items = plan.items.filter(
    (item) => selected.has(item.id) && item.action !== "advice",
  );
  if (items.length === 0) return;

  runBtn.disabled = true;
  closeBtn.disabled = true;
  result.hidden = true;
  status.textContent = "正在执行清理…";
  const messages: string[] = [];

  try {
    for (const item of items) {
      if (item.action === "quarantine_temp") {
        const tempPlan = await invoke<StewardPlan>("scan_disk_steward");
        if (tempPlan.candidates.length > 0) {
          const done = await invoke<StewardResult>("quarantine_disk_steward", {
            plan: tempPlan,
          });
          messages.push(done.summary);
        } else {
          messages.push(tempPlan.summary);
        }
      } else if (item.action === "quarantine_files" && item.paths.length > 0) {
        const done = await invoke<StewardResult>("quarantine_large_files", {
          files: item.paths,
        });
        messages.push(done.summary);
      }
    }
    result.textContent = messages.join("\n") || "没有执行任何清理动作。";
    result.hidden = false;
    status.textContent = "清理完成";
    selected.clear();
    runBtn.textContent = "清理选中";
    runBtn.disabled = true;
  } catch (e) {
    result.textContent = `清理失败：${e}`;
    result.hidden = false;
    status.textContent = "清理失败";
    updateFooter();
  } finally {
    closeBtn.disabled = false;
  }
}

async function loadMapStatus(): Promise<void> {
  try {
    const status = await invoke<DiskMapStatus>("disk_map_status");
    mapSummary.textContent = status.ready
      ? status.partial
        ? status.coverage_pct >= 99.5
          ? "部分地图 · 主要空间已覆盖（后台仍在补全，点开看已扫到的去向）"
          : `部分地图 · 覆盖率 ${status.coverage_pct.toFixed(1)}%（仍在后台补全，点开看已扫到的空间去向）`
        : `奕舒的后台 C 盘地图 · 覆盖率 ${status.coverage_pct.toFixed(1)}%（点开看空间去向）`
      : status.scanning
        ? "奕舒正在空闲时整理 C 盘地图（点开看进度）"
        : "奕舒会在你空闲时整理 C 盘地图（点开看说明）";
    mapText.textContent = status.text;
    mapBox.hidden = false;
    mapBox.open = status.ready && !(plan?.items.some((item) => item.action === "advice") ?? false);
  } catch {
    mapBox.hidden = true;
  }
}

async function loadMigrationSummary(): Promise<void> {
  try {
    const summary = await invoke<MigrationSummary>("migration_summary");
    if (summary.count === 0) {
      migrationBanner.hidden = true;
      return;
    }
    migrationText.textContent =
      `发现 ${summary.count} 项可搬到 D 盘，约 ${formatBytes(summary.total_bytes)}（D 盘剩 ${summary.dest_free_gb.toFixed(1)} GB）` +
      (summary.blocked_count > 0 ? ` · 另有 ${summary.blocked_count} 项被占用` : "") +
      (summary.suggestion_count > 0 ? ` · ${summary.suggestion_count} 项建议` : "");
    migrationBanner.hidden = false;
  } catch {
    migrationBanner.hidden = true;
  }
}

async function loadStaleSettings(): Promise<void> {
  try {
    const days = await invoke<number>("get_stale_settings");
    const text = String(days);
    staleDays.value = text;
    if (staleDays.value !== text) staleDays.value = "180";
  } catch {
    staleDays.value = "180";
  }
}

async function scanStale(): Promise<void> {
  const days = Number(staleDays.value) || 180;
  staleScan.disabled = true;
  staleHint.textContent = `正在读取 ≥${days} 天未修改的候选…`;
  try {
    const scanned = await invoke<CleanupPlan>("stale_cleanup_plan", { days });
    plan = scanned;
    renderPlan();
    staleHint.textContent = scanned.summary;
    void invoke("set_stale_days", { days }).catch(() => {});
  } catch (e) {
    staleHint.textContent = `扫描失败：${e}`;
  } finally {
    staleScan.disabled = false;
  }
}

async function load(): Promise<void> {
  void loadMapStatus();
  void loadMigrationSummary();
  void loadStaleSettings();
  try {
    plan = await invoke<CleanupPlan | null>("get_cleanup_plan");
  } catch (e) {
    summary.textContent = `读取清单失败：${e}`;
    empty.hidden = false;
    return;
  }
  if (plan) {
    renderPlan();
    return;
  }
  // 没有清单：可能正在生成（提前弹出的窗口），也可能从未扫描过
  summary.textContent = "正在读取扫描结果…";
  empty.hidden = true;
  try {
    const progress = await invoke<CleanupProgress>("get_cleanup_progress");
    if (progress.active || progress.done || progress.error) {
      renderProgress(progress);
      if (!progress.error) startProgressPolling();
      return;
    }
  } catch {
    /* 进度接口不可用时退回空状态 */
  }
  progressView.hidden = true;
  renderPlan();
}

runBtn.addEventListener("click", () => void runSelected());
staleScan.addEventListener("click", () => void scanStale());
staleDays.addEventListener("change", () => {
  const days = Number(staleDays.value) || 180;
  void invoke("set_stale_days", { days }).catch(() => {});
});
closeBtn.addEventListener("click", () => {
  stopProgressPolling();
  void win.hide();
});
migrationOpen.addEventListener("click", () => {
  void invoke("show_migration_window");
});
window.addEventListener("keydown", (event) => {
  if (event.key === "Escape") {
    stopProgressPolling();
    void win.hide();
  }
});

// Rust 在打开窗口后会调用它；窗口隐藏时也会重新加载最新清单
(window as unknown as { __yishuLoadCleanupPlan?: () => void }).__yishuLoadCleanupPlan =
  () => void load();

void load();

// 模块加载时已完成初始化；main.ts 只负责触发动态 import。
export function renderCleanup(): void {}

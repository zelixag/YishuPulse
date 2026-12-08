// 卡片窗口：按旧版 WPF XAML 逐块移植（头部灵珠/状态徽章/指标/摘要/动作/回复/输入）。
// 尺寸、圆角、配色、字号均对齐 YishuPulse.ps1 第 523-743 行的 XAML。

import { invoke } from "@tauri-apps/api/core";
import { LogicalPosition, LogicalSize, getCurrentWindow } from "@tauri-apps/api/window";

import { BreathState, BREATH_STEP_SEC } from "../shared/breath";
import {
  fetchDigest,
  fetchTelemetry,
  fetchWorkArea,
  openArchive,
  openLog,
  pickTheme,
  startMetabolize,
  type Telemetry,
  type WorkArea,
} from "../shared/telemetry";
import { THEMES, type Theme } from "../shared/themes";
import { pushYishuState } from "../shared/yishu-state";

const WIN_WIDTH = 376;
const WIN_HEIGHT_MIN = 226;
const MINI_WIDTH = 178;
const MINI_HEIGHT = 56;
const EDGE_MARGIN = 12;
const WAVE_W = 46;
const WAVE_H = 20;

interface SemanticMatch {
  id: string;
  name: string;
  hint: string;
  kind: string;
}

interface SemanticSearch {
  is_chat: boolean;
  matches: SemanticMatch[];
}

interface ComputerPlan {
  summary: string;
  commands: string[];
  read_only: boolean;
}

type AgentReply =
  | { kind: "text"; text: string }
  | { kind: "plan"; plan: ComputerPlan };

type AgentStepReply =
  | { kind: "plan"; summary: string; commands: string[]; read_only: boolean }
  | { kind: "done"; text: string };

interface ExecResult {
  exit_code: number;
  output: string;
}

interface OrganizeMove {
  from: string;
  to: string;
  name: string;
  category: string;
}

interface OrganizePlan {
  summary: string;
  moves: OrganizeMove[];
  total_files: number;
  total_bytes: number;
}

interface OrganizeResult {
  summary: string;
  moved: number;
  manifest: string;
}

interface StewardCandidate {
  path: string;
  name: string;
  size: number;
  modified: number;
  root: string;
}

interface StewardPlan {
  summary: string;
  candidates: StewardCandidate[];
  total_files: number;
  total_bytes: number;
}

interface StewardResult {
  summary: string;
  moved: number;
  failed: number;
  quarantine_dir: string;
  manifest: string;
}

interface LargeFilePlan {
  summary: string;
  candidates: StewardCandidate[];
  total_files: number;
  total_bytes: number;
  threshold_mb: number;
}

interface QuarantineBatch {
  dir: string;
  created: number;
  count: number;
  total_bytes: number;
  files: { name: string; size: number; original: string }[];
}

interface CleanupItem {
  id: string;
  priority: string;
  title: string;
  size_bytes: number;
  evidence: string;
  advice: string;
  action: string;
  paths: string[];
}

interface CleanupPlan {
  summary: string;
  items: CleanupItem[];
}

interface Route {
  tool: string;
  args: Record<string, unknown>;
}

interface HealthSnapshot {
  score: number;
  cpu: number;
  ram: number;
  gpu: number | null;
  c_free_gb: number;
  temp_mb: number;
  process_count: number;
  top_memory_name: string;
  top_memory_mb: number;
  state: string;
  message: string;
}

interface MigrationSummary {
  count: number;
  total_bytes: number;
  dest_free_gb: number;
}

interface EngineStatus {
  installed: boolean;
  path: string | null;
  version: string | null;
  has_gateway_token: boolean;
  gateway_base: string | null;  model: string | null;
  token_expires_at: number | null;
}

const TEMPLATE = `
<div class="card" id="card">
  <div class="card-aura"></div>
  <div class="card-content">
    <div class="header">
      <div class="orb" id="orb" title="单击：陪你深呼吸一次 · 双击：切换灵珠/卡片">
        <div class="orb-ripple" id="ripple"></div>
        <div class="orb-halo" id="halo"></div>
        <div class="orb-alien" id="alien">
          <svg viewBox="0 0 38 38" aria-hidden="true">
            <defs>
              <radialGradient id="alienHeadGrad" cx="36%" cy="28%" r="82%">
                <stop offset="0" stop-color="#0A1622"/>
                <stop offset="0.55" stop-color="#02050A"/>
                <stop offset="1" stop-color="#000000"/>
              </radialGradient>
              <linearGradient id="alienEyeGrad" x1="0" y1="0" x2="1" y2="0.8">
                <stop offset="0" stop-color="#F0FCFF"/>
                <stop offset="0.5" stop-color="#7DD3FC"/>
                <stop offset="1" stop-color="#38BDF8"/>
              </linearGradient>
            </defs>
            <path d="M19 0.8 C28.5 1 34.5 7 34 16.8 C33.6 25 28.5 33.5 19 37 C9.5 33.5 4.4 25 4 16.8 C3.5 7 9.5 1 19 0.8 Z"
                  fill="url(#alienHeadGrad)" stroke="#38BDF8" stroke-opacity="0.12" stroke-width="0.8"/>
            <path d="M8.4 17.4 C11.7 13.2 16.2 13.6 17.6 16.2 C16.2 18.8 11.7 19.2 8.4 17.4 Z"
                  fill="url(#alienEyeGrad)" transform="rotate(12 13 16.4)"/>
            <path d="M29.6 17.4 C26.3 13.2 21.8 13.6 20.4 16.2 C21.8 18.8 26.3 19.2 29.6 17.4 Z"
                  fill="url(#alienEyeGrad)" transform="rotate(-12 25 16.4)"/>
            <ellipse id="mouth" cx="19" cy="29.6" rx="4.2" ry="0.8" fill="var(--accent, #7DD3FC)" opacity="0"/>
          </svg>
        </div>
      </div>
      <div class="title-area">
        <span class="app-title">YishuPulse</span>
        <span class="badge" id="badge">平静吐息</span>
      </div>
      <div class="header-actions">
        <canvas id="cardWave" class="card-wave"></canvas>
        <button id="engineBtn" class="chip" title="AI 引擎设置">AI</button>
        <button id="modeBtn" class="chip" title="切换迷你呼吸灵珠 / 完整卡片">灵珠</button>
        <button id="pinBtn" class="chip" title="切换置顶显示">置顶</button>
        <button id="hideBtn" class="chip" title="收起至托盘（桌面背景仍会持续呼吸）">—</button>
      </div>
    </div>

    <div class="metrics" id="metricsRow">
      <div class="metric">
        <span class="metric-label">CPU 脉搏</span>
        <span class="metric-value" id="cpuText">--%</span>
      </div>
      <div class="metric">
        <span class="metric-label">内存呼吸</span>
        <span class="metric-value" id="ramText">--%</span>
      </div>
      <div class="metric">
        <span class="metric-label">GPU 负载</span>
        <span class="metric-value" id="gpuText">--%</span>
      </div>
      <div class="metric">
        <span class="metric-label">C盘余量</span>
        <span class="metric-value" id="diskText">--G</span>
      </div>
    </div>

    <div class="health" id="healthLine">
      <span class="health-dot" id="healthDot"></span>
      <span class="health-text" id="healthText">身体状态：监测中…</span>
    </div>

    <div class="digest" id="digestText">桌面背景已在底层同步吐息…</div>

    <div class="actions" id="actionRow">
      <button id="cleanBtn" class="btn btn-primary">立即代谢</button>
      <button id="archiveBtn" class="btn btn-ghost">下载归档</button>
      <button id="logBtn" class="btn btn-ghost">早报日志</button>
    </div>

    <div class="reply" id="replyBorder" hidden>
      <div class="reply-head">
        <span class="reply-title">奕舒 · Claude</span>
        <div class="reply-actions">
          <button id="copyReplyBtn" class="mini-btn">复制</button>
          <button id="closeReplyBtn" class="mini-btn">×</button>
        </div>
      </div>
      <div class="reply-text" id="replyText"></div>
    </div>

    <div class="engine" id="enginePanel" hidden>
      <div class="engine-head">
        <span class="engine-title">AI 引擎</span>
        <span class="engine-state" id="engineState">检测中…</span>
      </div>
      <div class="engine-desc" id="engineDesc"></div>
      <div class="engine-actions">
        <button id="installEngineBtn" class="mini-btn engine-primary">一键安装</button>
        <button id="refreshEngineBtn" class="mini-btn">重新检测</button>
        <button id="clearEngineBtn" class="mini-btn" hidden>断开内测</button>
        <button id="dismissEngineBtn" class="mini-btn">稍后</button>
      </div>
      <div class="engine-redeem" id="engineRedeem" hidden>
        <input id="inviteInput" type="text" autocomplete="off" spellcheck="false" placeholder="内测码，例如 YISHU-BETA-1" />
        <button id="redeemBtn" class="mini-btn engine-primary">兑换</button>
      </div>
      <div class="engine-own" id="engineOwn" hidden>没有内测码？也可以直接使用本机 Claude 登录或自己的 API Key。</div>
    </div>

    <div class="plan" id="planPanel" hidden>
      <div class="plan-head">
        <span class="plan-title" id="planTitle">奕舒的电脑操作方案</span>
        <span class="plan-warn">执行前请确认</span>
      </div>
      <div class="plan-summary" id="planSummary"></div>
      <div class="plan-commands" id="planCommands"></div>
      <div class="plan-actions">
        <button id="runPlanBtn" class="btn btn-run">执行</button>
        <button id="cancelPlanBtn" class="btn btn-ghost">取消</button>
      </div>
    </div>

    <div class="suggest" id="suggestPanel" hidden></div>

    <div class="chat" id="chatRow">
      <div class="chat-input">
        <span class="chat-placeholder" id="chatPlaceholder">说句话打开应用，或让奕舒操作电脑… (Esc收起)</span>
        <input id="chatBox" type="text" autocomplete="off" spellcheck="false" />
      </div>
      <button id="runBtn" class="btn btn-run" hidden>打开</button>
      <button id="askBtn" class="btn btn-ask">问奕舒</button>
    </div>
  </div>
</div>
`;

function must<T extends HTMLElement>(id: string): T {
  const node = document.getElementById(id);
  if (!node) throw new Error(`缺少元素 #${id}`);
  return node as T;
}

/** #AARRGGBB → rgba()；CSS 的 8 位 hex 是 #RRGGBBAA，不能直接复用旧版字符串。 */
function argbToRgba(value: string): string {
  const hex = value.replace("#", "");
  if (hex.length === 8) {
    const a = parseInt(hex.slice(0, 2), 16) / 255;
    const r = parseInt(hex.slice(2, 4), 16);
    const g = parseInt(hex.slice(4, 6), 16);
    const b = parseInt(hex.slice(6, 8), 16);
    return `rgba(${r}, ${g}, ${b}, ${a.toFixed(3)})`;
  }
  return value;
}

export function renderCard(): void {
  document.body.classList.add("card-body");
  document.body.innerHTML = TEMPLATE;

  const win = getCurrentWindow();
  const dpr = window.devicePixelRatio || 1;

  const card = must<HTMLElement>("card");
  const orb = must<HTMLElement>("orb");
  const alien = must<HTMLElement>("alien");
  const halo = must<HTMLElement>("halo");
  const ripple = must<HTMLElement>("ripple");
  const mouth = document.getElementById("mouth") as unknown as SVGEllipseElement;
  const badge = must<HTMLElement>("badge");
  const cpuText = must<HTMLElement>("cpuText");
  const ramText = must<HTMLElement>("ramText");
  const gpuText = must<HTMLElement>("gpuText");
  const diskText = must<HTMLElement>("diskText");
  const digestText = must<HTMLElement>("digestText");
  const healthDot = must<HTMLElement>("healthDot");
  const healthText = must<HTMLElement>("healthText");
  const modeBtn = must<HTMLButtonElement>("modeBtn");
  const pinBtn = must<HTMLButtonElement>("pinBtn");
  const hideBtn = must<HTMLButtonElement>("hideBtn");
  const cleanBtn = must<HTMLButtonElement>("cleanBtn");
  const archiveBtn = must<HTMLButtonElement>("archiveBtn");
  const logBtn = must<HTMLButtonElement>("logBtn");
  const replyBorder = must<HTMLElement>("replyBorder");
  const replyText = must<HTMLElement>("replyText");
  const copyReplyBtn = must<HTMLButtonElement>("copyReplyBtn");
  const closeReplyBtn = must<HTMLButtonElement>("closeReplyBtn");
  const engineBtn = must<HTMLButtonElement>("engineBtn");
  const enginePanel = must<HTMLElement>("enginePanel");
  const engineState = must<HTMLElement>("engineState");
  const engineDesc = must<HTMLElement>("engineDesc");
  const installEngineBtn = must<HTMLButtonElement>("installEngineBtn");
  const refreshEngineBtn = must<HTMLButtonElement>("refreshEngineBtn");
  const clearEngineBtn = must<HTMLButtonElement>("clearEngineBtn");
  const dismissEngineBtn = must<HTMLButtonElement>("dismissEngineBtn");
  const engineRedeem = must<HTMLElement>("engineRedeem");
  const engineOwn = must<HTMLElement>("engineOwn");
  const inviteInput = must<HTMLInputElement>("inviteInput");
  const redeemBtn = must<HTMLButtonElement>("redeemBtn");
  const chatBox = must<HTMLInputElement>("chatBox");
  const chatPlaceholder = must<HTMLElement>("chatPlaceholder");
  const askBtn = must<HTMLButtonElement>("askBtn");
  const suggestPanel = must<HTMLElement>("suggestPanel");
  const runBtn = must<HTMLButtonElement>("runBtn");
  const planPanel = must<HTMLElement>("planPanel");
  const planTitle = must<HTMLElement>("planTitle");
  const planSummary = must<HTMLElement>("planSummary");
  const planCommands = must<HTMLElement>("planCommands");
  const runPlanBtn = must<HTMLButtonElement>("runPlanBtn");
  const cancelPlanBtn = must<HTMLButtonElement>("cancelPlanBtn");
  const wave = must<HTMLCanvasElement>("cardWave");
  const wctx = wave.getContext("2d");

  if (wctx) {
    wave.width = Math.round(WAVE_W * dpr);
    wave.height = Math.round(WAVE_H * dpr);
    wave.style.width = `${WAVE_W}px`;
    wave.style.height = `${WAVE_H}px`;
    wctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  }

  let mini = false;
  let pinned = true;
  let busy = false;
  let cleanBusy = false;
  let replyVisible = false;
  let replyWasVisible = false;
  let talkUntil = 0;
  let sighUntil = 0;
  let theme: Theme = THEMES.calm;
  let telemetry: Telemetry = {
    cpu: 0,
    ram: 0,
    c_free: 0,
    gpu: null,
    blend: true,
    alien: true,
  };
  let workArea: WorkArea = { x: 0, y: 0, width: 1920, height: 1080 };
  let lastW = 0;
  let lastH = 0;
  let digestTimer: number | undefined;
  let semanticMatches: SemanticMatch[] = [];
  let isChatIntent = false;
  let searchSeq = 0;
  let migrationHint = "";
  let searchTimer: number | undefined;
  let pendingPlan: ComputerPlan | null = null;
  let pendingOrganize: OrganizePlan | null = null;
  let pendingSteward: StewardPlan | null = null;
  let pendingLarge: LargeFilePlan | null = null;
  const selectedLarge = new Set<string>();
  let pendingCleanup: CleanupPlan | null = null;
  const selectedCleanup = new Set<string>();
  let agentBusy = false;
  let engineBusy = false;
  let engineDismissed = window.localStorage.getItem("yishu-engine-dismissed") === "1";
  let loop: {
    task: string;
    step: number;
    history: string[];
    maxSteps: number;
    mode: "general" | "disk";
    snapshot?: string;
  } | null = null;

  const breath = new BreathState(theme.period);
  let b = 0;

  function applyTheme(next: Theme): void {
    const [r, g, b2] = next.rgb;
    const style = document.documentElement.style;
    style.setProperty("--accent", `rgb(${r}, ${g}, ${b2})`);
    style.setProperty("--accent-08", `rgba(${r}, ${g}, ${b2}, 0.078)`);
    style.setProperty("--accent-15", `rgba(${r}, ${g}, ${b2}, 0.149)`);
    style.setProperty("--accent-18", `rgba(${r}, ${g}, ${b2}, 0.18)`);
    style.setProperty("--accent-20", `rgba(${r}, ${g}, ${b2}, 0.2)`);
    style.setProperty("--accent-27", `rgba(${r}, ${g}, ${b2}, 0.267)`);
    style.setProperty("--accent-33", `rgba(${r}, ${g}, ${b2}, 0.333)`);
    badge.textContent = next.label;
    badge.style.background = argbToRgba(next.badgeBg);
    badge.style.color = next.badgeFg;
  }

  function setDigest(text: string): void {
    digestText.textContent = text;
    if (digestTimer !== undefined) window.clearTimeout(digestTimer);
    digestTimer = window.setTimeout(() => {
      digestTimer = undefined;
      void refreshDigest();
    }, 8000);
  }

  async function refreshDigest(): Promise<void> {
    try {
      const line = await fetchDigest();
      if (line) {
        digestText.textContent = migrationHint ? `${line} · ${migrationHint}` : line;
      }
    } catch (e) {
      console.warn("card: 日志摘要读取失败", e);
    }
  }

  async function syncTelemetry(): Promise<void> {
    try {
      telemetry = await fetchTelemetry();
    } catch (e) {
      console.warn("card: 遥测失败", e);
      return;
    }
    cpuText.textContent = `${telemetry.cpu}%`;
    ramText.textContent = `${telemetry.ram}%`;
    gpuText.textContent = telemetry.gpu == null ? "--%" : `${telemetry.gpu}%`;
    const cFree = Number.isInteger(telemetry.c_free)
      ? `${telemetry.c_free}`
      : telemetry.c_free.toFixed(1);
    diskText.textContent = `${cFree}G`;
    theme = Date.now() < sighUntil ? THEMES.sigh : pickTheme(telemetry.cpu);
    breath.targetPeriod = theme.period;
    applyTheme(theme);
  }

  async function syncHealth(): Promise<void> {
    try {
      const snapshot = await invoke<HealthSnapshot | null>("health_snapshot");
      if (!snapshot) return;
      healthText.textContent = snapshot.message;
      healthDot.className = `health-dot ${snapshot.state}`;
      healthText.title = `进程 ${snapshot.process_count} · 临时 ${snapshot.temp_mb}MB · 最高内存 ${
        snapshot.top_memory_name || "--"
      } ${snapshot.top_memory_mb}MB`;
    } catch (e) {
      console.warn("card: 健康状态读取失败", e);
    }
  }

  function contentHeight(): number {
    return Math.max(WIN_HEIGHT_MIN, Math.ceil(card.getBoundingClientRect().height) + 16);
  }

  async function place(w: number, h: number): Promise<void> {
    const right = (workArea.x + workArea.width) / dpr - w - EDGE_MARGIN;
    const bottom = (workArea.y + workArea.height) / dpr - h - EDGE_MARGIN;
    try {
      await win.setPosition(
        new LogicalPosition(Math.max(0, right), Math.max(0, bottom)),
      );
    } catch (e) {
      console.warn("card: 定位失败", e);
    }
  }

  async function applySize(): Promise<void> {
    const w = mini ? MINI_WIDTH : WIN_WIDTH;
    const h = mini ? MINI_HEIGHT : contentHeight();
    if (w !== lastW || h !== lastH) {
      lastW = w;
      lastH = h;
      try {
        await win.setSize(new LogicalSize(w, h));
      } catch (e) {
        console.warn("card: 调整尺寸失败", e);
      }
    }
    await place(w, h);
  }

  function showReply(text: string): void {
    replyText.textContent = text;
    replyVisible = true;
    if (mini) {
      replyWasVisible = true;
      setDigest("奕舒有新回复，展开卡片就能看~");
      return;
    }
    replyBorder.hidden = false;
    void applySize();
  }

  // ---------- AI 引擎（CLI 检测 / 一键安装 / 内测码） ----------

  function setEngineState(text: string, kind: "ok" | "warn" | "error" = "warn"): void {
    engineState.textContent = text;
    engineState.className = `engine-state ${kind}`;
  }

  function showEnginePanel(): void {
    enginePanel.hidden = false;
    void applySize();
  }

  function hideEnginePanel(): void {
    enginePanel.hidden = true;
    void applySize();
  }

  async function refreshEngine(auto = true, force = false): Promise<void> {
    if (engineBusy) return;
    try {
      const status = await invoke<EngineStatus>("engine_status");
      installEngineBtn.hidden = status.installed;
      refreshEngineBtn.hidden = false;
      dismissEngineBtn.hidden = false;

      if (!status.installed) {
        setEngineState("未安装", "warn");
        engineDesc.textContent = "需要 Claude Code CLI 才能对话。官方安装器，不需要 Node.js。";
        engineRedeem.hidden = true;
        engineOwn.hidden = true;
        clearEngineBtn.hidden = true;
        showEnginePanel();
        return;
      }

      if (status.has_gateway_token) {
        setEngineState("已就绪", "ok");
        engineDesc.textContent = `内测额度已连接${status.version ? ` · ${status.version}` : ""}`;
        engineRedeem.hidden = true;
        engineOwn.hidden = true;
        clearEngineBtn.hidden = false;
        if (force || !auto) {
          showEnginePanel();
        } else {
          hideEnginePanel();
        }
        return;
      }

      setEngineState("已安装", "ok");
      engineDesc.textContent = "可直接使用本机 Claude 登录；输入内测码则使用内测额度。";
      engineRedeem.hidden = false;
      engineOwn.hidden = false;
      clearEngineBtn.hidden = true;
      if (auto && engineDismissed && !force) {
        hideEnginePanel();
      } else {
        showEnginePanel();
      }
    } catch (e) {
      setEngineState("检测失败", "error");
      engineDesc.textContent = `引擎检测失败：${e}`;
      showEnginePanel();
    }
  }

  async function installEngine(): Promise<void> {
    if (engineBusy) return;
    engineBusy = true;
    installEngineBtn.disabled = true;
    installEngineBtn.textContent = "安装中…";
    setEngineState("安装中…", "warn");
    engineDesc.textContent = "正在从 Anthropic 官方渠道安装 Claude Code，可能需要几分钟…";
    try {
      await invoke<EngineStatus>("install_claude");
      engineDismissed = false;
      window.localStorage.removeItem("yishu-engine-dismissed");
      setDigest("Claude Code 安装完成，正在检测…");
      await refreshEngine(false);
    } catch (e) {
      setEngineState("安装失败", "error");
      engineDesc.textContent = `${e}`;
      showEnginePanel();
    } finally {
      engineBusy = false;
      installEngineBtn.disabled = false;
      installEngineBtn.textContent = "一键安装";
    }
  }

  async function redeemEngine(): Promise<void> {
    if (engineBusy) return;
    const code = inviteInput.value.trim();
    if (!code) {
      setEngineState("请输入内测码", "warn");
      inviteInput.focus();
      return;
    }
    engineBusy = true;
    redeemBtn.disabled = true;
    redeemBtn.textContent = "兑换中…";
    setEngineState("兑换中…", "warn");
    try {
      await invoke<EngineStatus>("redeem_invite", { code });
      inviteInput.value = "";
      engineDismissed = false;
      window.localStorage.removeItem("yishu-engine-dismissed");
      setEngineState("已就绪", "ok");
      engineDesc.textContent = "内测额度已连接，可以开始对话了。";
      setDigest("内测额度已就绪");
      window.setTimeout(() => hideEnginePanel(), 1500);
    } catch (e) {
      setEngineState("兑换失败", "error");
      engineDesc.textContent = `${e}`;
      showEnginePanel();
    } finally {
      engineBusy = false;
      redeemBtn.disabled = false;
      redeemBtn.textContent = "兑换";
    }
  }

  async function clearEngine(): Promise<void> {
    if (engineBusy) return;
    engineBusy = true;
    clearEngineBtn.disabled = true;
    setEngineState("断开中…", "warn");
    try {
      await invoke<EngineStatus>("clear_engine_token");
      setDigest("已断开内测额度，改用本机 Claude 登录");
      await refreshEngine(false, true);
    } catch (e) {
      setEngineState("断开失败", "error");
      engineDesc.textContent = `${e}`;
      showEnginePanel();
    } finally {
      engineBusy = false;
      clearEngineBtn.disabled = false;
    }
  }

  function maybeEngineError(e: unknown): void {
    const text = String(e);
    if (
      /Claude Code CLI|claude\.exe|还没检测到|内测凭证|内测网关|内测额度/.test(
        text,
      )
    ) {
      engineDismissed = false;
      void refreshEngine(false, true);
    }
  }

  function updatePlaceholder(): void {
    chatPlaceholder.classList.toggle("hidden", chatBox.value.length > 0);
  }

  function clearSuggestions(): void {
    semanticMatches = [];
    isChatIntent = false;
    suggestPanel.hidden = true;
    suggestPanel.replaceChildren();
    runBtn.hidden = true;
  }

  function scheduleSuggestions(): void {
    if (searchTimer !== undefined) window.clearTimeout(searchTimer);
    searchTimer = window.setTimeout(() => {
      searchTimer = undefined;
      void updateSuggestions();
    }, 120);
  }

  async function updateSuggestions(): Promise<void> {
    const query = chatBox.value.trim();
    if (!query) {
      searchSeq++;
      clearSuggestions();
      void applySize();
      return;
    }
    const seq = ++searchSeq;
    try {
      const result = await invoke<SemanticSearch>("semantic_search", { query });
      if (seq !== searchSeq) return;

      semanticMatches = result.matches;
      isChatIntent = result.is_chat;
      suggestPanel.replaceChildren();
      semanticMatches.forEach((match, index) => {
        const pill = document.createElement("button");
        const primary = index === 0 && !isChatIntent;
        pill.className = `suggest-pill${primary ? " top" : ""}`;
        pill.textContent = match.name;
        pill.title = `${match.hint} — 点击立即打开`;
        pill.addEventListener("click", () => void launchMatch(match));
        suggestPanel.appendChild(pill);
      });
      const visible = semanticMatches.length > 0;
      suggestPanel.hidden = !visible;
      runBtn.hidden = !visible || isChatIntent;
      if (visible) {
        runBtn.title = `点击打开：${semanticMatches[0].name}（${semanticMatches[0].hint}）`;
      }
      void applySize();
    } catch (e) {
      console.warn("card: 语义搜索失败", e);
      clearSuggestions();
      void applySize();
    }
  }

  async function launchMatch(match: SemanticMatch): Promise<void> {
    try {
      const message = await invoke<string>("launch_semantic", { id: match.id });
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest(message);
      void applySize();
    } catch (e) {
      setDigest(`启动失败：${e}`);
    }
  }

    async function fastWebSearch(keyword: string): Promise<void> {
    try {
      const message = await invoke<string>("web_search", { query: keyword });
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest(message);
      void applySize();
    } catch (e) {
      setDigest(`搜索失败：${e}`);
    }
  }

  async function fastMemoryReport(): Promise<void> {
    try {
      const output = await invoke<string>("top_memory_processes");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      showReply(output);
      setDigest("按内存占用排序 · 前 5");
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      setDigest(`查询失败：${e}`);
    }
  }

  async function fastUndoOrganize(): Promise<void> {
    try {
      const message = await invoke<string>("undo_last_organize");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      showReply(message);
      setDigest("已撤销上次整理");
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      setDigest(`撤销失败：${e}`);
    }
  }

  async function fastOpenChatLog(): Promise<void> {
    try {
      await invoke("open_chat_log");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest("已打开对话记录");
    } catch (e) {
      setDigest(`打开失败：${e}`);
    }
  }

  async function fastHealthReport(): Promise<void> {
    try {
      const snapshot = await invoke<HealthSnapshot>("health_snapshot");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      showReply(
        `${snapshot.message}
CPU ${snapshot.cpu}% · 内存 ${snapshot.ram}% · GPU ${
          snapshot.gpu == null ? "--" : `${snapshot.gpu}%`
        } · C盘余 ${snapshot.c_free_gb}G · 临时 ${snapshot.temp_mb}MB`,
      );
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      void applySize();
    }
  }

  async function fastMigrationScan(): Promise<void> {
    try {
      await invoke("show_migration_window");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest("已打开「搬到 D 盘」：只列用户数据/开发缓存，确认后才搬。");
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      void applySize();
    }
  }

  async function launchByQuery(query: string): Promise<void> {
    try {
      const result = await invoke<SemanticSearch>("semantic_search", { query });
      const top = result.matches[0];
      if (top) {
        await launchMatch(top);
      } else {
        await openWebFallback(query);
      }
    } catch {
      await openWebFallback(query);
    }
  }

  async function openFolder(path: string): Promise<void> {
    try {
      const message = await invoke<string>("open_folder", { path });
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest(message);
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      void applySize();
    }
  }

  function renderOrganizePlan(plan: OrganizePlan): void {
    replyBorder.hidden = true;
    replyVisible = false;
    pendingPlan = null;
    pendingSteward = null;
    pendingLarge = null;
    selectedLarge.clear();
    pendingCleanup = null;
    selectedCleanup.clear();
    planCommands.classList.remove("cleanup-list");
    planTitle.textContent = "下载整理 · 待确认";
    runPlanBtn.textContent = "执行";
    planSummary.textContent = plan.summary;
    planCommands.replaceChildren();
    const preview = plan.moves.slice(0, 40);
    for (const move of preview) {
      const block = document.createElement("pre");
      block.className = "plan-command";
      block.textContent = `${move.name}  →  ${move.category}`;
      planCommands.appendChild(block);
    }
    if (plan.moves.length > preview.length) {
      const more = document.createElement("pre");
      more.className = "plan-command";
      more.textContent = `…还有 ${plan.moves.length - preview.length} 个文件`;
      planCommands.appendChild(more);
    }
    runPlanBtn.disabled = false;
    cancelPlanBtn.disabled = false;
    planPanel.hidden = false;
    if (mini) {
      setDigest("奕舒有下载整理方案，展开卡片查看~");
    }
    void applySize();
  }

  function formatBytes(bytes: number): string {
    if (bytes >= 1_073_741_824) return `${(bytes / 1_073_741_824).toFixed(2)} GB`;
    if (bytes >= 1_048_576) return `${(bytes / 1_048_576).toFixed(1)} MB`;
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  function renderStewardPlan(plan: StewardPlan): void {
    replyBorder.hidden = true;
    replyVisible = false;
    pendingPlan = null;
    pendingOrganize = null;
    pendingLarge = null;
    selectedLarge.clear();
    pendingCleanup = null;
    selectedCleanup.clear();
    planCommands.classList.remove("cleanup-list");
    planTitle.textContent = "C盘管家 · 待隔离";
    runPlanBtn.textContent = "隔离";
    planSummary.textContent = plan.summary;
    planCommands.replaceChildren();
    const preview = plan.candidates.slice(0, 20);
    for (const candidate of preview) {
      const block = document.createElement("pre");
      block.className = "plan-command";
      block.textContent = `${candidate.name}  ·  ${formatBytes(candidate.size)}  ·  ${candidate.root}`;
      planCommands.appendChild(block);
    }
    if (plan.candidates.length > preview.length) {
      const more = document.createElement("pre");
      more.className = "plan-command";
      more.textContent = `…还有 ${plan.candidates.length - preview.length} 个旧临时文件`;
      planCommands.appendChild(more);
    }
    runPlanBtn.disabled = false;
    cancelPlanBtn.disabled = false;
    planPanel.hidden = false;
    if (mini) {
      setDigest("C盘管家有隔离方案，展开卡片查看~");
    }
    void applySize();
  }

  async function startDiskSteward(): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "扫描中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    loop = null;
    pendingPlan = null;
    pendingOrganize = null;
    pendingSteward = null;
    showReply("正在扫描 C 盘临时文件（只看 7 天前的旧文件）…");
    pushYishuState("thinking");
    try {
      const plan = await invoke<StewardPlan>("scan_disk_steward");
      if (plan.candidates.length === 0) {
        showReply(plan.summary);
        pushYishuState("speaking");
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        void applySize();
        return;
      }
      pendingSteward = plan;
      renderStewardPlan(plan);
      askBtn.textContent = "待确认";
      pushYishuState("idle");
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function executeSteward(): Promise<void> {
    if (!pendingSteward || agentBusy) return;
    const plan = pendingSteward;
    agentBusy = true;
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = true;
    pushYishuState("thinking");
    try {
      const result = await invoke<StewardResult>("quarantine_disk_steward", { plan });
      pendingSteward = null;
      hidePlan();
      showReply(result.summary);
      talkUntil = Date.now() + 9000;
      pushYishuState("speaking");
    } catch (e) {
      pendingSteward = null;
      hidePlan();
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      agentBusy = false;
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function fastUndoQuarantine(): Promise<void> {
    try {
      const message = await invoke<string>("undo_last_quarantine");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      showReply(message);
      setDigest("已撤销上次 C 盘清理");
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      void applySize();
    }
  }

  function renderLargePlan(plan: LargeFilePlan): void {
    replyBorder.hidden = true;
    replyVisible = false;
    pendingPlan = null;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = plan;
    selectedLarge.clear();
    pendingCleanup = null;
    selectedCleanup.clear();
    planCommands.classList.remove("cleanup-list");
    planTitle.textContent = "C盘管家 · 大文件";
    planSummary.textContent = `${plan.summary} 勾选要隔离的文件。`;
    planCommands.replaceChildren();

    for (const candidate of plan.candidates) {
      const row = document.createElement("label");
      row.className = "plan-pick";
      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.value = candidate.path;
      const name = document.createElement("span");
      name.className = "plan-pick-name";
      name.textContent = candidate.name;
      name.title = candidate.path;
      const size = document.createElement("span");
      size.className = "plan-pick-size";
      size.textContent = `${formatBytes(candidate.size)} · ${candidate.root}`;
      checkbox.addEventListener("change", () => {
        if (checkbox.checked) selectedLarge.add(candidate.path);
        else selectedLarge.delete(candidate.path);
        const count = selectedLarge.size;
        runPlanBtn.disabled = count === 0;
        runPlanBtn.textContent = count > 0 ? `隔离选中 (${count})` : "隔离选中";
      });
      row.append(checkbox, name, size);
      planCommands.appendChild(row);
    }

    runPlanBtn.textContent = "隔离选中";
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = false;
    planPanel.hidden = false;
    if (mini) {
      setDigest("C盘管家找到大文件，展开卡片查看~");
    }
    void applySize();
  }

  function renderCleanupPlan(plan: CleanupPlan): void {
    replyBorder.hidden = true;
    replyVisible = false;
    pendingPlan = null;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = null;
    pendingCleanup = null;
    selectedLarge.clear();
    selectedCleanup.clear();
    hidePlan();
    showReply("清理清单已生成，正在打开弹窗…");
    void invoke("show_cleanup_window", { plan })
      .then(() => {
        setDigest("清理清单已打开");
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        pushYishuState("idle");
        void applySize();
      })
      .catch((e) => {
        showReply(`⚠ 打开清理弹窗失败：${e}`);
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        pushYishuState("idle");
        void applySize();
      });
  }

  async function startCleanupScan(query: string): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    loop = null;
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "扫描中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    hidePlan();
    pendingPlan = null;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = null;
    pendingCleanup = null;
    selectedLarge.clear();
    selectedCleanup.clear();
    showReply("正在只读扫描 C 盘，进度和我在做什么都显示在清理窗口里…");
    pushYishuState("thinking");
    try {
      await invoke("show_cleanup_progress", { question: query }).catch((e) => {
        console.warn("card: 提前打开清理窗口失败", e);
      });
      const plan = await invoke<CleanupPlan>("cleanup_plan", { question: query });
      if (plan.items.length === 0) {
        showReply(plan.summary);
        pushYishuState("speaking");
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        void applySize();
        return;
      }
      renderCleanupPlan(plan);
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function executeCleanup(): Promise<void> {
    if (!pendingCleanup || agentBusy) return;
    const items = pendingCleanup.items.filter(
      (item) => selectedCleanup.has(item.id) && item.action !== "advice",
    );
    if (items.length === 0) return;
    agentBusy = true;
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = true;
    pushYishuState("thinking");
    const messages: string[] = [];
    try {
      for (const item of items) {
        if (item.action === "quarantine_temp") {
          const plan = await invoke<StewardPlan>("scan_disk_steward");
          if (plan.candidates.length > 0) {
            const result = await invoke<StewardResult>("quarantine_disk_steward", { plan });
            messages.push(result.summary);
          } else {
            messages.push(plan.summary);
          }
        } else if (item.action === "quarantine_files") {
          if (item.paths.length > 0) {
            const result = await invoke<StewardResult>("quarantine_large_files", {
              files: item.paths,
            });
            messages.push(result.summary);
          }
        }
      }
      pendingCleanup = null;
      selectedCleanup.clear();
      hidePlan();
      showReply(messages.join("\n") || "没有执行任何清理动作。");
      talkUntil = Date.now() + 9000;
      pushYishuState("speaking");
    } catch (e) {
      pendingCleanup = null;
      selectedCleanup.clear();
      hidePlan();
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      agentBusy = false;
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function startLargeFiles(): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "扫描中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    loop = null;
    pendingPlan = null;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = null;
    selectedLarge.clear();
    showReply("正在扫描下载/桌面/文档/视频/图片里的大文件…");
    pushYishuState("thinking");
    try {
      const plan = await invoke<LargeFilePlan>("scan_large_files");
      if (plan.candidates.length === 0) {
        showReply(plan.summary);
        pushYishuState("speaking");
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        void applySize();
        return;
      }
      renderLargePlan(plan);
      askBtn.textContent = "待确认";
      pushYishuState("idle");
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function executeLargeFiles(): Promise<void> {
    if (!pendingLarge || selectedLarge.size === 0 || agentBusy) return;
    const files = [...selectedLarge];
    agentBusy = true;
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = true;
    pushYishuState("thinking");
    try {
      const result = await invoke<StewardResult>("quarantine_large_files", { files });
      pendingLarge = null;
      selectedLarge.clear();
      hidePlan();
      showReply(result.summary);
      talkUntil = Date.now() + 9000;
      pushYishuState("speaking");
    } catch (e) {
      pendingLarge = null;
      selectedLarge.clear();
      hidePlan();
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      agentBusy = false;
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function fastQuarantineInfo(): Promise<void> {
    try {
      const batches = await invoke<QuarantineBatch[]>("list_quarantine");
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      if (batches.length === 0) {
        showReply("隔离区是空的。说「清理 C 盘临时文件」或「找大文件」可以开始。");
      } else {
        const totalBytes = batches.reduce((sum, batch) => sum + batch.total_bytes, 0);
        const totalFiles = batches.reduce((sum, batch) => sum + batch.count, 0);
        const latest = batches[0];
        const when = new Date(latest.created * 1000).toLocaleString("zh-CN", {
          hour12: false,
        });
        showReply(
          `隔离区：${batches.length} 批，${totalFiles} 个文件，共 ${formatBytes(totalBytes)}。\n` +
            `最新：${when}，${latest.count} 个文件，${formatBytes(latest.total_bytes)}。\n` +
            `说「恢复隔离」恢复最新一批，或「清空隔离区」永久清空（会二次确认）。`,
        );
      }
      pushYishuState("idle");
      void applySize();
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      void applySize();
    }
  }

  async function fastEmptyQuarantine(): Promise<void> {
    if (busy) return;
    if (!window.confirm("清空隔离区会永久删除里面所有文件，确定继续？")) return;
    if (!window.confirm("再确认一次：永久删除，无法恢复。确定清空？")) return;
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "清空中…";
    try {
      const message = await invoke<string>("empty_quarantine", { confirm: "清空" });
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      showReply(message);
      setDigest("隔离区已清空");
      pushYishuState("idle");
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function startOrganizeDownloads(): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "整理中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    loop = null;
    pendingPlan = null;
    pendingOrganize = null;
    showReply("正在扫描下载文件夹…");
    pushYishuState("thinking");
    try {
      const plan = await invoke<OrganizePlan>("plan_downloads_organize");
      if (plan.moves.length === 0) {
        showReply(plan.summary);
        pushYishuState("speaking");
        busy = false;
        askBtn.disabled = false;
        askBtn.textContent = "问奕舒";
        void applySize();
        return;
      }
      pendingOrganize = plan;
      renderOrganizePlan(plan);
      pushYishuState("idle");
    } catch (e) {
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function executeOrganize(): Promise<void> {
    if (!pendingOrganize || agentBusy) return;
    const plan = pendingOrganize;
    agentBusy = true;
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = true;
    pushYishuState("thinking");
    try {
      const result = await invoke<OrganizeResult>("apply_downloads_organize", {
        plan,
      });
      pendingOrganize = null;
      hidePlan();
      showReply(result.summary);
      talkUntil = Date.now() + 9000;
      pushYishuState("speaking");
    } catch (e) {
      pendingOrganize = null;
      hidePlan();
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      agentBusy = false;
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      void applySize();
    }
  }

  async function executePending(): Promise<void> {
    if (pendingCleanup) {
      await executeCleanup();
      return;
    }
    if (pendingLarge) {
      await executeLargeFiles();
      return;
    }
    if (pendingSteward) {
      await executeSteward();
      return;
    }
    if (pendingOrganize) {
      await executeOrganize();
      return;
    }
    await executePlan();
  }

  async function openWebFallback(query: string): Promise<void> {
    try {
      const message = await invoke<string>("open_web_app", { query });
      chatBox.value = "";
      updatePlaceholder();
      searchSeq++;
      clearSuggestions();
      setDigest(message);
      void applySize();
    } catch {
      const keyword = query
        .replace(/^(?:帮我|请|麻烦)?\s*(?:打开|启动|开一下|开启|运行|进入)\s*/, "")
        .replace(/(网页版|官网|一下|吧|呀|啊)$/g, "")
        .trim();
      await fastWebSearch(`${keyword || query} 官网 网页版`);
    }
  }

  function looksLikeRefusal(text: string): boolean {
    const reply = text.trim();
    const markers = [
      "没有执行权限",
      "我这边没有执行",
      "没有权限",
      "无法执行",
      "不能直接操作",
      "我不能操作",
      "卡在授权",
      "授权环节",
      "你在地址栏输入",
      "手动操作最快",
      "建议你用系统自带的",
      "没法帮你",
    ];
    return markers.some((marker) => reply.includes(marker));
  }

  function hidePlan(): void {
    planPanel.hidden = true;
    planTitle.textContent = "奕舒的电脑操作方案";
    planSummary.textContent = "";
    planCommands.replaceChildren();
    runPlanBtn.textContent = "执行";
    pendingLarge = null;
    selectedLarge.clear();
    pendingCleanup = null;
    selectedCleanup.clear();
    planCommands.classList.remove("cleanup-list");
    void applySize();
  }

  function renderPlan(plan: ComputerPlan): void {
    replyBorder.hidden = true;
    replyVisible = false;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = null;
    selectedLarge.clear();
    pendingCleanup = null;
    selectedCleanup.clear();
    planCommands.classList.remove("cleanup-list");
    planTitle.textContent = "奕舒的电脑操作方案";
    runPlanBtn.textContent = "执行";
    const prefix = loop ? `第 ${loop.step} 步 · ` : "";
    planSummary.textContent = `${prefix}${
      plan.summary || "奕舒准备执行以下命令："
    }`;
    planCommands.replaceChildren();
    for (const command of plan.commands) {
      const block = document.createElement("pre");
      block.className = "plan-command";
      block.textContent = command;
      planCommands.appendChild(block);
    }
    runPlanBtn.disabled = false;
    cancelPlanBtn.disabled = false;
    planPanel.hidden = false;
    if (mini) {
      setDigest("奕舒有电脑操作方案，展开卡片查看~");
    }
    void applySize();
  }

  async function finishLoop(text: string): Promise<void> {
    loop = null;
    pendingPlan = null;
    hidePlan();
    showReply(text.trim() || "完成");
    talkUntil = Date.now() + 9000;
    pushYishuState("speaking");
    busy = false;
    askBtn.disabled = false;
    askBtn.textContent = "问奕舒";
    void applySize();
  }

  async function runLoopStep(): Promise<void> {
    const current = loop;
    if (!current) return;
    if (current.step >= current.maxSteps) {
      await finishLoop("已经执行了 4 步，先停在这里。你可以继续让我做下一步。");
      return;
    }
    current.step += 1;
    if (current.step > 1) {
      showReply(`奕舒正在继续第 ${current.step} 步…`);
    }
    try {
      const reply = await invoke<AgentStepReply>("agent_step", {
        task: current.task,
        lastOutput: current.history.length
          ? current.history.join("\n---\n")
          : null,
        step: current.step,
        mode: current.mode,
        snapshot: current.snapshot ?? null,
      });
      if (reply.kind === "done") {
        await finishLoop(reply.text);
        return;
      }
      const plan: ComputerPlan = {
        summary: reply.summary,
        commands: reply.commands,
        read_only: reply.read_only,
      };
      pendingPlan = plan;
      if (plan.read_only) {
        setDigest(`第 ${current.step} 步：执行只读探查…`);
        const result = await invoke<ExecResult>("execute_computer_action", {
          commands: plan.commands,
        });
        current.history.push(
          `第 ${current.step} 步输出:\n${
            result.output.trim() || `(exit=${result.exit_code})`
          }`,
        );
        await runLoopStep();
      } else {
        renderPlan(plan);
        pushYishuState("idle");
      }
    } catch (e) {
      await finishLoop(`⚠ ${e}`);
    }
  }

  async function startAgentLoop(
    task: string,
    mode: "general" | "disk" = "general",
  ): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    loop = { task, step: 0, history: [], maxSteps: 4, mode };
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = mode === "disk" ? "诊断中…" : "思考中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    showReply(
      mode === "disk"
        ? "奕舒正在诊断 C 盘：先看整体，再找大块占用…"
        : "奕舒开始处理…",
    );
    pushYishuState("thinking");
    await runLoopStep();
  }

  async function executePlan(): Promise<void> {
    if (!pendingPlan || agentBusy) return;
    const plan = pendingPlan;
    agentBusy = true;
    runPlanBtn.disabled = true;
    cancelPlanBtn.disabled = true;
    pushYishuState("thinking");
    try {
      const result = await invoke<ExecResult>("execute_computer_action", {
        commands: plan.commands,
      });
      const output =
        result.output.trim() || `执行完成（exit=${result.exit_code}）`;
      if (loop) {
        loop.history.push(`第 ${loop.step} 步输出:\n${output}`);
        pendingPlan = null;
        hidePlan();
        await runLoopStep();
      } else {
        showReply(output);
        pendingPlan = null;
        hidePlan();
        pushYishuState("idle");
      }
    } catch (e) {
      maybeEngineError(e);
      if (loop) {
        await finishLoop(`⚠ ${e}`);
      } else {
        showReply(`⚠ ${e}`);
        pendingPlan = null;
        hidePlan();
        pushYishuState("idle");
      }
    } finally {
      agentBusy = false;
      void applySize();
    }
  }

  function cancelPlan(): void {
    if (agentBusy) return;
    pendingPlan = null;
    const hadOrganize = pendingOrganize !== null;
    const hadSteward = pendingSteward !== null;
    const hadLarge = pendingLarge !== null;
    const hadCleanup = pendingCleanup !== null;
    pendingOrganize = null;
    pendingSteward = null;
    pendingLarge = null;
    pendingCleanup = null;
    selectedLarge.clear();
    selectedCleanup.clear();
    hidePlan();
    if (loop || hadOrganize || hadSteward || hadLarge || hadCleanup) {
      loop = null;
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
      pushYishuState("idle");
    }
    setDigest("已取消电脑操作");
  }

  async function runAgent(query: string): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    busy = true;
    askBtn.disabled = true;
    askBtn.textContent = "思考中…";
    chatBox.value = "";
    updatePlaceholder();
    searchSeq++;
    clearSuggestions();
    showReply("奕舒正在思考…");
    pushYishuState("thinking");
    let retryAsAgent = false;
    try {
      const reply = await invoke<AgentReply>("yishu_agent", { prompt: query });
      if (reply.kind === "plan") {
        pendingPlan = reply.plan;
        if (reply.plan.read_only) {
          setDigest("只读查询，正在自动执行…");
          await executePlan();
        } else {
          renderPlan(reply.plan);
          pushYishuState("idle");
        }
      } else if (looksLikeRefusal(reply.text)) {
        retryAsAgent = true;
        setDigest("奕舒改用执行模式，正在生成方案…");
      } else {
        showReply(reply.text);
        talkUntil = Date.now() + 9000;
        pushYishuState("speaking");
      }
    } catch (e) {
      maybeEngineError(e);
      showReply(`⚠ ${e}`);
      pushYishuState("idle");
    } finally {
      busy = false;
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
    }
    if (retryAsAgent) {
      await startAgentLoop(query);
    }
  }

  function toggleMini(): void {
    mini = !mini;
    document.body.classList.toggle("mini", mini);
    modeBtn.textContent = mini ? "展开" : "灵珠";
    if (mini) {
      replyWasVisible = replyVisible;
      replyBorder.hidden = true;
    } else if (replyWasVisible) {
      replyBorder.hidden = false;
    }
    void applySize();
  }

  // 供 Rust 托盘「切换灵珠 / 完整卡片」调用
  (window as unknown as { __yishuToggleMini?: () => void }).__yishuToggleMini =
    toggleMini;

  // 供 Rust file_watch 在 C 盘出现大文件时弹提示
  (
    window as unknown as {
      __yishuFileAlert?: (path: string, size: number) => void;
    }
  ).__yishuFileAlert = (path, size) => {
    if (document.body.classList.contains("mini")) toggleMini();
    showReply(
      `检测到 ${path}（${formatBytes(size)}）刚写入 C 盘。如果这是下载/保存的文件，建议放到 D 盘：说「哪些能搬到D盘」或托盘「搬到 D 盘」。`,
    );
    talkUntil = Date.now() + 9000;
    pushYishuState("speaking");
    void applySize();
  };

  function sigh(): void {
    sighUntil = Date.now() + 12000;
    theme = THEMES.sigh;
    breath.targetPeriod = THEMES.sigh.period;
    applyTheme(theme);
    setDigest("陪你深呼吸一次…");
    pushYishuState("sighing");
  }

  function updateOrb(value: number): void {
    const talk =
      busy || Date.now() < talkUntil
        ? Math.abs(Math.sin(breath.talkPhase * 8))
        : 0;
    alien.style.transform = `scale(${0.86 + 0.34 * value})`;
    alien.style.opacity = `${0.82 + 0.18 * value}`;
    halo.style.transform = `scale(${0.78 + 0.58 * value})`;
    halo.style.opacity = `${0.2 + 0.6 * value}`;
    if (breath.phase >= 0.46) {
      const rt = (breath.phase - 0.46) / 0.54;
      ripple.style.transform = `scale(${0.95 + 1.25 * rt})`;
      ripple.style.opacity = `${Math.max(0, 0.58 * (1 - rt) * (1 - rt))}`;
    } else {
      ripple.style.opacity = "0";
    }
    mouth.rx.baseVal.value = 4.2 * (1 + 0.3 * talk);
    mouth.ry.baseVal.value = 0.8 * (1 + 3.2 * talk);
    mouth.style.opacity = talk > 0.02 ? "0.85" : "0";
  }

  function drawWave(value: number): void {
    if (!wctx) return;
    wctx.clearRect(0, 0, WAVE_W, WAVE_H);
    const [r, g, b2] = theme.rgb;
    const amp = 2.2 + 4.4 * (0.25 + 0.75 * value) + Math.min(40, telemetry.cpu) / 20;
    wctx.strokeStyle = `rgba(${r}, ${g}, ${b2}, 0.92)`;
    wctx.lineWidth = 1.5;
    wctx.lineJoin = "round";
    wctx.beginPath();
    const steps = 22;
    for (let i = 0; i <= steps; i++) {
      const nx = i / steps;
      const env = Math.sin(nx * Math.PI);
      const waveVal = Math.sin(nx * 2.6 * Math.PI - breath.waveScroll);
      const x = nx * WAVE_W;
      const y = 10 - waveVal * env * amp;
      if (i === 0) wctx.moveTo(x, y);
      else wctx.lineTo(x, y);
    }
    wctx.stroke();
  }

  // ---------- 事件 ----------

  // 旧版卡片除按钮/输入框/回复文本外，按住任意位置都能拖动
  card.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    const target = e.target as HTMLElement;
    if (target.closest("button, input, .orb, .reply-text")) return;
    void win.startDragging().catch((err) => console.warn("card: 拖动失败", err));
  });

  let clickTimer: number | undefined;
  orb.addEventListener("click", () => {
    if (clickTimer !== undefined) window.clearTimeout(clickTimer);
    clickTimer = window.setTimeout(() => {
      clickTimer = undefined;
      sigh();
    }, 220);
  });
  orb.addEventListener("dblclick", () => {
    if (clickTimer !== undefined) window.clearTimeout(clickTimer);
    toggleMini();
  });

  modeBtn.addEventListener("click", toggleMini);
  pinBtn.classList.add("active");

  async function syncPinned(): Promise<void> {
    try {
      pinned = await win.isAlwaysOnTop();
      pinBtn.classList.toggle("active", pinned);
    } catch (e) {
      console.warn("card: 读取置顶状态失败", e);
    }
  }
  // 托盘/热键每次呼出都会重新置顶，聚焦时同步按钮颜色
  window.addEventListener("focus", () => void syncPinned());

  pinBtn.addEventListener("click", () => {
    pinned = !pinned;
    pinBtn.classList.toggle("active", pinned);
    void win.setAlwaysOnTop(pinned).catch((e) => console.warn("card: 置顶失败", e));
  });
  hideBtn.addEventListener("click", () => void win.hide());
  window.addEventListener("keydown", (e) => {
    if (e.key === "Escape") void win.hide();
  });

  cleanBtn.addEventListener("click", async () => {
    if (cleanBusy) return;
    cleanBusy = true;
    cleanBtn.disabled = true;
    cleanBtn.textContent = "代谢中…";
    setDigest("正在做深度新陈代谢（清缓存 · 归档下载）…");
    try {
      await startMetabolize();
    } catch (e) {
      setDigest(`代谢启动失败：${e}`);
    }
    window.setTimeout(() => {
      cleanBusy = false;
      cleanBtn.disabled = false;
      cleanBtn.textContent = "立即代谢";
      void refreshDigest();
    }, 60000);
  });
  archiveBtn.addEventListener("click", async () => {
    try {
      await openArchive();
      setDigest("已打开下载归档目录");
    } catch (e) {
      setDigest(`打开失败：${e}`);
    }
  });
  logBtn.addEventListener("click", async () => {
    try {
      await openLog();
      setDigest("已打开新陈代谢日志");
    } catch (e) {
      setDigest(`打开失败：${e}`);
    }
  });

  copyReplyBtn.addEventListener("click", async () => {
    const text = replyText.textContent ?? "";
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setDigest("已复制奕舒的回复");
    } catch {
      setDigest("复制失败，请手动选中复制");
    }
  });
  closeReplyBtn.addEventListener("click", () => {
    replyBorder.hidden = true;
    replyVisible = false;
    replyWasVisible = false;
    replyText.textContent = "";
    void applySize();
  });

  chatBox.addEventListener("input", () => {
    updatePlaceholder();
    scheduleSuggestions();
  });
  async function routeAndAct(query: string): Promise<void> {
    if (busy) {
      setDigest("奕舒还在处理上一个问题，稍等一下下…");
      return;
    }
    askBtn.disabled = true;
    askBtn.textContent = "理解中…";
    let route: Route | null = null;
    try {
      route = await invoke<Route>("route_intent", { query });
    } catch (e) {
      console.warn("card: 语义路由失败，回退 chat", e);
    } finally {
      askBtn.disabled = false;
      askBtn.textContent = "问奕舒";
    }
    if (!route) {
      await runAgent(query);
      return;
    }
    const args = route.args || {};
    const textArg = (key: string): string => {
      const value = args[key];
      return typeof value === "string" && value.trim() ? value : query;
    };
    switch (route.tool) {
      case "cleanup_scan":
        await startCleanupScan(textArg("question"));
        return;
      case "quarantine_temp":
        await startDiskSteward();
        return;
      case "large_files":
        await startLargeFiles();
        return;
      case "quarantine_info":
        await fastQuarantineInfo();
        return;
      case "undo_quarantine":
        await fastUndoQuarantine();
        return;
      case "empty_quarantine":
        await fastEmptyQuarantine();
        return;
      case "organize_downloads":
        await startOrganizeDownloads();
        return;
      case "undo_organize":
        await fastUndoOrganize();
        return;
      case "web_search":
        await fastWebSearch(textArg("query"));
        return;
      case "launch_app":
        await launchByQuery(textArg("query"));
        return;
      case "open_folder":
        await openFolder(textArg("path"));
        return;
      case "migration_scan":
        await fastMigrationScan();
        return;
      case "memory_report":
        await fastMemoryReport();
        return;
      case "health_report":
        await fastHealthReport();
        return;
      case "open_chat_log":
        await fastOpenChatLog();
        return;
      case "agent_task":
        await startAgentLoop(textArg("task"));
        return;
      default:
        await runAgent(query);
    }
  }

  async function handleEnter(): Promise<void> {
    if (searchTimer !== undefined) {
      window.clearTimeout(searchTimer);
      searchTimer = undefined;
    }
    const query = chatBox.value.trim();
    if (!query) return;
    await routeAndAct(query);
  }

  chatBox.addEventListener("keydown", (e) => {
    if (e.key === "Enter") {
      e.preventDefault();
      void handleEnter();
    }
  });
  async function askOrAct(): Promise<void> {
    const query = chatBox.value.trim();
    if (!query) return;
    await routeAndAct(query);
  }

  askBtn.addEventListener("click", () => void askOrAct());
  runBtn.addEventListener("click", () => {
    if (semanticMatches.length > 0) {
      void launchMatch(semanticMatches[0]);
    }
  });
  runPlanBtn.addEventListener("click", () => void executePending());
  cancelPlanBtn.addEventListener("click", cancelPlan);

  installEngineBtn.addEventListener("click", () => void installEngine());
  refreshEngineBtn.addEventListener("click", () => void refreshEngine(false));
  engineBtn.addEventListener("click", () => {
    engineDismissed = false;
    void refreshEngine(false, true);
  });
  clearEngineBtn.addEventListener("click", () => void clearEngine());
  dismissEngineBtn.addEventListener("click", () => {
    engineDismissed = true;
    window.localStorage.setItem("yishu-engine-dismissed", "1");
    hideEnginePanel();
  });
  redeemBtn.addEventListener("click", () => void redeemEngine());
  inviteInput.addEventListener("keydown", (event) => {
    if (event.key === "Enter") {
      event.preventDefault();
      void redeemEngine();
    }
  });

  // ---------- 启动 ----------

  applyTheme(theme);

  let lastFrame = performance.now();
  let acc = 0;
  const frame = (now: number): void => {
    acc += (now - lastFrame) / 1000;
    lastFrame = now;
    let steps = 0;
    while (acc >= BREATH_STEP_SEC && steps < 20) {
      acc -= BREATH_STEP_SEC;
      b = breath.step(telemetry.cpu);
      steps++;
    }
    updateOrb(b);
    drawWave(b);
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);

  void (async () => {
    try {
      workArea = await fetchWorkArea();
    } catch (e) {
      console.warn("card: 工作区读取失败", e);
    }
    await applySize();
    await syncTelemetry();
    await refreshDigest();
    try {
      const summary = await invoke<MigrationSummary>("migration_summary");
      if (summary.count > 0) {
        migrationHint = `${summary.count} 项可搬到D盘（约 ${formatBytes(summary.total_bytes)}）`;
        await refreshDigest();
      }
    } catch {
      // 地图未就绪或 D 盘不可用时静默跳过
    }
    await syncHealth();
    await refreshEngine(true);
    window.setInterval(() => void syncTelemetry(), 2000);
    window.setInterval(() => void refreshDigest(), 30000);
    window.setInterval(() => void syncHealth(), 5000);
  })();
}

import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";

const label = getCurrentWindow().label;

if (label === "card") {
  renderCard();
} else {
  renderWallpaper();
}

/** 壁纸窗口：呼吸光环 + 浮游光点（验证 WebView2 嵌入 WorkerW 后持续渲染） */
function renderWallpaper() {
  document.body.classList.add("wallpaper");

  const canvas = document.createElement("canvas");
  canvas.id = "breath";
  document.body.appendChild(canvas);

  const hud = document.createElement("div");
  hud.className = "hud";
  document.body.appendChild(hud);

  const ctx = canvas.getContext("2d")!;
  let w = 0;
  let h = 0;
  const resize = () => {
    w = canvas.width = window.innerWidth;
    h = canvas.height = window.innerHeight;
  };
  window.addEventListener("resize", resize);
  resize();

  type Particle = {
    x: number;
    y: number;
    vx: number;
    vy: number;
    r: number;
    a: number;
  };
  const particles: Particle[] = Array.from({ length: 70 }, () => ({
    x: Math.random(),
    y: Math.random(),
    vx: (Math.random() - 0.5) * 0.0006,
    vy: -0.0002 - Math.random() * 0.0006,
    r: 0.5 + Math.random() * 1.8,
    a: 0.2 + Math.random() * 0.6,
  }));

  let t = 0;
  let frames = 0;
  const frame = () => {
    t += 0.016;
    frames++;

    ctx.fillStyle = "#040a16";
    ctx.fillRect(0, 0, w, h);

    const cx = w / 2;
    const cy = h / 2;
    const base = Math.min(w, h) * 0.16;
    const r = base * (1 + 0.08 * Math.sin(t * 1.4));

    const g = ctx.createRadialGradient(cx, cy, r * 0.15, cx, cy, r * 2.1);
    g.addColorStop(0, "rgba(90, 210, 255, 0.30)");
    g.addColorStop(0.45, "rgba(40, 120, 200, 0.10)");
    g.addColorStop(1, "rgba(4, 10, 22, 0)");
    ctx.fillStyle = g;
    ctx.beginPath();
    ctx.arc(cx, cy, r * 2.1, 0, Math.PI * 2);
    ctx.fill();

    ctx.strokeStyle = `rgba(120, 220, 255, ${0.25 + 0.15 * Math.sin(t * 1.4)})`;
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.arc(cx, cy, r, 0, Math.PI * 2);
    ctx.stroke();

    for (const p of particles) {
      p.x += p.vx;
      p.y += p.vy;
      if (p.y < -0.02) {
        p.y = 1.02;
        p.x = Math.random();
      }
      if (p.x < -0.02) p.x = 1.02;
      if (p.x > 1.02) p.x = -0.02;
      ctx.fillStyle = `rgba(140, 220, 255, ${p.a})`;
      ctx.beginPath();
      ctx.arc(p.x * w, p.y * h, p.r, 0, Math.PI * 2);
      ctx.fill();
    }

    hud.textContent = `TAURI SPIKE · WorkerW 壁纸 · ${frames} 帧`;
    requestAnimationFrame(frame);
  };
  frame();
}

/** 卡片窗口：输入问题 → 异步调 Rust → 显示回复 */
function renderCard() {
  document.body.classList.add("card-body");
  document.body.innerHTML = `
    <div class="card" data-tauri-drag-region>
      <div class="card-title" data-tauri-drag-region>奕舒 · Tauri Spike</div>
      <textarea id="q" placeholder="输入问题，回车发送…"></textarea>
      <div class="row">
        <button id="ask">问奕舒</button>
        <span id="status"></span>
      </div>
      <div id="reply"></div>
    </div>`;

  const q = document.querySelector<HTMLTextAreaElement>("#q")!;
  const btn = document.querySelector<HTMLButtonElement>("#ask")!;
  const status = document.querySelector<HTMLElement>("#status")!;
  const reply = document.querySelector<HTMLElement>("#reply")!;

  let busy = false;
  const ask = async () => {
    const text = q.value.trim();
    if (!text || busy) return;
    busy = true;
    btn.disabled = true;
    status.textContent = "思考中…";
    reply.textContent = "";
    try {
      const out = await invoke<string>("ask_claude", { prompt: text });
      reply.textContent = out;
    } catch (e) {
      reply.textContent = `出错：${e}`;
    } finally {
      busy = false;
      btn.disabled = false;
      status.textContent = "";
    }
  };

  btn.addEventListener("click", ask);
  q.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !e.shiftKey) {
      e.preventDefault();
      ask();
    }
  });
  q.focus();
}

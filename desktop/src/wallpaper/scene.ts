// 壁纸场景绘制：照搬旧版 WPF 的图层顺序与参数
// （原壁纸 36% → 暗角 → 光环 → 三环 → 大外星人 → 光点 → 底部波纹 + 状态药丸）。
// 主屏画全部；副屏只画原壁纸、暗角、光环（与旧版一致）。

import type { Theme } from "../shared/themes";
import type { YishuState } from "../shared/yishu-state";
import type { Panel } from "./panels";

const BASE_RGB = "4, 10, 22";
const WAVE_WIDTH = 680;
const WAVE_HEIGHT = 32;
const FOOTER_MARGIN_BOTTOM = 56;

function rgba(rgb: [number, number, number], alpha: number): string {
  return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${alpha})`;
}

// ---------- 光点 ----------

export interface Mote {
  baseX: number;
  baseY: number;
  size: number;
  speedY: number;
  phase: number;
  baseOpacity: number;
  maxH: number;
}

/** 旧版用 .NET Random(202612)；这里用等价种子的 mulberry32，分布接近即可。 */
function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

export function createMotes(panel: Panel): Mote[] {
  const rng = mulberry32(202612);
  const motes: Mote[] = [];
  for (let i = 0; i < 18; i++) {
    motes.push({
      baseX: panel.w * (0.16 + 0.68 * rng()),
      baseY: panel.h * (0.18 + 0.66 * rng()),
      size: 3 + Math.floor(rng() * 5),
      speedY: 0.14 + 0.22 * rng(),
      phase: rng() * Math.PI * 2,
      baseOpacity: 0.2 + 0.45 * rng(),
      maxH: panel.h,
    });
  }
  return motes;
}

/** 每个 90ms 步向上飘，越过 10% 高度后回到 88% 处。 */
export function stepMotes(motes: Mote[]): void {
  for (const m of motes) {
    m.baseY -= m.speedY;
    if (m.baseY < m.maxH * 0.1) m.baseY = m.maxH * 0.88;
  }
}

// ---------- 场景 ----------

export interface SceneState {
  theme: Theme;
  b: number;
  phase: number;
  waveScroll: number;
  talk: number;
  cpu: number;
  ram: number;
  cFree: number;
  gpu: number | null;
  blend: boolean;
  alien: boolean;
  yishuState: YishuState;
  /** 1=睁眼，0=闭眼 */
  blink: number;
  nowMs: number;
  wallpaper: HTMLImageElement | null;
  motes: Mote[];
}

export function drawScene(
  ctx: CanvasRenderingContext2D,
  width: number,
  height: number,
  panels: Panel[],
  state: SceneState,
): void {
  ctx.fillStyle = `rgb(${BASE_RGB})`;
  ctx.fillRect(0, 0, width, height);

  for (const panel of panels) {
    ctx.save();
    ctx.beginPath();
    ctx.rect(panel.x, panel.y, panel.w, panel.h);
    ctx.clip();
    ctx.translate(panel.x, panel.y);
    drawPanel(ctx, panel, state);
    ctx.restore();
  }
}

function drawPanel(ctx: CanvasRenderingContext2D, panel: Panel, state: SceneState): void {
  const { w, h } = panel;
  drawWallpaperImage(ctx, w, h, state.wallpaper, state.blend);
  drawVignette(ctx, w, h);
  drawAura(ctx, panel, state);
  if (!panel.primary) return;
  drawRings(ctx, w, h, state);
  if (state.alien) drawAlien(ctx, w, h, state);
  drawMotes(ctx, state);
  drawFooter(ctx, w, h, state);
}

function drawWallpaperImage(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  img: HTMLImageElement | null,
  blend: boolean,
): void {
  if (!img || !img.complete || img.naturalWidth === 0) return;
  const scale = Math.max(w / img.naturalWidth, h / img.naturalHeight);
  const dw = img.naturalWidth * scale;
  const dh = img.naturalHeight * scale;
  ctx.save();
  ctx.globalAlpha = blend ? 0.36 : 0;
  ctx.drawImage(img, (w - dw) / 2, (h - dh) / 2, dw, dh);
  ctx.restore();
}

function drawVignette(ctx: CanvasRenderingContext2D, w: number, h: number): void {
  ctx.save();
  ctx.translate(w / 2, h / 2);
  ctx.scale(w, h);
  const g = ctx.createRadialGradient(0, 0, 0, 0, 0, 0.72);
  g.addColorStop(0, "rgba(4, 10, 22, 0.1176)");
  g.addColorStop(1, "rgba(3, 7, 16, 0.6471)");
  ctx.fillStyle = g;
  ctx.fillRect(-0.5, -0.5, 1, 1);
  ctx.restore();
}

function drawAura(ctx: CanvasRenderingContext2D, panel: Panel, state: SceneState): void {
  const { w, h, primary } = panel;
  const size = primary ? 920 : 720;
  const scale = primary ? 0.86 + 0.34 * state.b : 0.88 + 0.24 * state.b;

  ctx.save();
  ctx.translate(w / 2, h / 2);
  ctx.scale(scale, scale);
  const g = ctx.createRadialGradient(0, 0, 0, 0, 0, size / 2);
  g.addColorStop(0, rgba(state.theme.rgb, 145 / 255));
  g.addColorStop(0.48, rgba(state.theme.rgb, 48 / 255));
  g.addColorStop(1, `rgba(${BASE_RGB}, 0)`);
  ctx.globalAlpha = 0.38 + 0.56 * state.b;
  ctx.fillStyle = g;
  ctx.beginPath();
  ctx.arc(0, 0, size / 2, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

const RING_SPECS = [
  { size: 320, offset: 0, baseAlpha: 76, thick: 1.4 },
  { size: 500, offset: 0.22, baseAlpha: 52, thick: 1.1 },
  { size: 700, offset: 0.45, baseAlpha: 34, thick: 0.9 },
];

function drawRings(ctx: CanvasRenderingContext2D, w: number, h: number, state: SceneState): void {
  for (const spec of RING_SPECS) {
    let rp = state.phase - spec.offset;
    if (rp < 0) rp += 1;
    const scale = 0.76 + 0.68 * rp;
    const alpha = Math.max(
      0,
      Math.min(1, (spec.baseAlpha * Math.sin(rp * Math.PI)) / 255),
    );
    ctx.strokeStyle = rgba(state.theme.rgb, alpha);
    ctx.lineWidth = spec.thick;
    ctx.beginPath();
    ctx.arc(w / 2, h / 2, (spec.size / 2) * scale, 0, Math.PI * 2);
    ctx.stroke();
  }
}

/**
 * 经典灰人剪影：近黑头型 + 大杏仁形发光眼 + 背后星云光。
 * 参考用户给的图片；嘴只在说话时出现。
 */
function drawAlien(ctx: CanvasRenderingContext2D, w: number, h: number, state: SceneState): void {
  const { rgb } = state.theme;
  const scale = 0.97 + 0.05 * state.b;
  ctx.save();
  ctx.translate(w / 2, h / 2);
  ctx.scale(scale, scale);

  // 背后星云光：拉长的椭圆，把黑色剪影衬出来
  ctx.save();
  ctx.scale(1.9, 0.8);
  const halo = ctx.createRadialGradient(0, 0, 20, 0, 0, 300);
  halo.addColorStop(0, rgba(rgb, 0.1));
  halo.addColorStop(0.5, rgba(rgb, 0.04));
  halo.addColorStop(1, rgba(rgb, 0));
  ctx.fillStyle = halo;
  ctx.beginPath();
  ctx.arc(0, 0, 300, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();

  ctx.translate(-150, -160);

  // 经典灰人头型：圆顶、收窄的下巴
  const head = new Path2D();
  head.moveTo(150, 18);
  head.bezierCurveTo(222, 22, 268, 88, 258, 168);
  head.bezierCurveTo(250, 234, 214, 286, 150, 302);
  head.bezierCurveTo(86, 286, 50, 234, 42, 168);
  head.bezierCurveTo(32, 88, 78, 22, 150, 18);
  head.closePath();

  const headGrad = ctx.createRadialGradient(108, 88, 8, 150, 160, 210);
  headGrad.addColorStop(0, "#06101b");
  headGrad.addColorStop(0.55, "#02050a");
  headGrad.addColorStop(1, "#000000");
  ctx.fillStyle = headGrad;
  ctx.fill(head);

  // 极淡的边缘光，避免黑头在暗背景里糊掉
  ctx.strokeStyle = rgba(rgb, 0.12);
  ctx.lineWidth = 1.2;
  ctx.stroke(head);

  const thinking = state.yishuState === "thinking";
  const sighing = state.yishuState === "sighing";
  const eyeOpen = (thinking ? 0.72 : sighing ? 0.55 : 1) * state.blink;
  const gazeX = Math.sin(state.nowMs * 0.00035) * 2.2;
  const gazeY = Math.cos(state.nowMs * 0.00027) * 1.2;

  // 思考时：头内快速扫描线
  if (thinking) {
    ctx.save();
    ctx.clip(head);
    const scanY = 26 + ((state.nowMs * 0.12) % 268);
    const scan = ctx.createLinearGradient(30, scanY, 270, scanY);
    scan.addColorStop(0, rgba(rgb, 0));
    scan.addColorStop(0.5, rgba(rgb, 0.14));
    scan.addColorStop(1, rgba(rgb, 0));
    ctx.fillStyle = scan;
    ctx.fillRect(30, scanY, 240, 1.4);
    ctx.restore();
  }

  // 大杏仁眼：会眨眼、会随情绪收窄、会轻微看向别处
  drawAlienEye(ctx, 103 + gazeX, 152 + gazeY, 36, 24, 14, rgb, eyeOpen, thinking);
  drawAlienEye(ctx, 197 + gazeX, 152 + gazeY, 36, 24, -14, rgb, eyeOpen, thinking);

  // 只有说话时才出现的能量嘴
  if (state.talk > 0.02) {
    drawMouthSeam(ctx, 150, 255, 26, state.talk, rgb);
  }

  // 思考时的外圈：快速旋转弧 + 向外扩散的思维脉冲
  if (thinking) {
    ctx.save();
    ctx.translate(150, 160);
    ctx.rotate(state.nowMs * 0.0016);
    ctx.strokeStyle = rgba(rgb, 0.24);
    ctx.lineWidth = 1.2;
    for (let k = 0; k < 3; k++) {
      const start = k * ((Math.PI * 2) / 3);
      ctx.beginPath();
      ctx.arc(0, 0, 148, start, start + 0.7);
      ctx.stroke();
    }
    ctx.restore();

    const pulse = (state.nowMs % 1500) / 1500;
    ctx.strokeStyle = rgba(rgb, 0.18 * (1 - pulse));
    ctx.lineWidth = 1;
    ctx.beginPath();
    ctx.ellipse(
      150,
      160,
      122 + pulse * 42,
      137 + pulse * 42,
      0,
      0,
      Math.PI * 2,
    );
    ctx.stroke();
  }

  ctx.restore();
}

function drawAlienEye(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  halfW: number,
  halfH: number,
  angleDeg: number,
  rgb: [number, number, number],
  open: number,
  thinking: boolean,
): void {
  ctx.save();
  ctx.translate(cx, cy);
  ctx.rotate((angleDeg * Math.PI) / 180);
  ctx.scale(1, Math.max(0.06, open));

  const grad = ctx.createLinearGradient(-halfW, -halfH * 0.4, halfW, halfH * 0.4);
  grad.addColorStop(0, "rgba(240, 252, 255, 0.98)");
  grad.addColorStop(0.45, "rgba(125, 211, 252, 0.96)");
  grad.addColorStop(1, "rgba(56, 189, 248, 0.62)");

  ctx.shadowColor = rgba(rgb, 0.9);
  ctx.shadowBlur = thinking ? 30 : 22;
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.moveTo(-halfW, 0);
  ctx.quadraticCurveTo(-halfW * 0.1, -halfH, halfW, 0);
  ctx.quadraticCurveTo(-halfW * 0.1, halfH * 0.9, -halfW, 0);
  ctx.closePath();
  ctx.fill();
  ctx.restore();
}

function drawMouthSeam(
  ctx: CanvasRenderingContext2D,
  cx: number,
  cy: number,
  halfW: number,
  talk: number,
  rgb: [number, number, number],
): void {
  ctx.save();
  ctx.globalCompositeOperation = "lighter";
  ctx.shadowColor = rgba(rgb, 0.65);
  ctx.shadowBlur = 8;
  const grad = ctx.createLinearGradient(cx - halfW, 0, cx + halfW, 0);
  grad.addColorStop(0, rgba(rgb, 0));
  grad.addColorStop(0.5, rgba(rgb, 0.8));
  grad.addColorStop(1, rgba(rgb, 0));
  ctx.fillStyle = grad;
  ctx.beginPath();
  ctx.ellipse(cx, cy, halfW, 0.8 + 4 * talk, 0, 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

function drawMotes(ctx: CanvasRenderingContext2D, state: SceneState): void {
  const color = rgba(state.theme.rgb, 200 / 255);
  for (const m of state.motes) {
    const dx = Math.sin(state.waveScroll * 0.35 + m.phase) * 10;
    const opacity = Math.max(0.08, Math.min(0.85, m.baseOpacity * (0.45 + 0.55 * state.b)));
    ctx.globalAlpha = opacity;
    ctx.fillStyle = color;
    ctx.beginPath();
    ctx.arc(m.baseX + dx, m.baseY, m.size / 2, 0, Math.PI * 2);
    ctx.fill();
  }
  ctx.globalAlpha = 1;
}

function drawFooter(ctx: CanvasRenderingContext2D, w: number, h: number, state: SceneState): void {
  const pillH = 26;
  const pillCenterY = h - FOOTER_MARGIN_BOTTOM - pillH / 2;
  const waveCenterY = h - FOOTER_MARGIN_BOTTOM - pillH - 6 - WAVE_HEIGHT / 2;

  drawWave(ctx, w, waveCenterY, state);

  const stateLabel =
    state.yishuState === "thinking"
      ? "思考中…"
      : state.yishuState === "speaking"
        ? "回应中"
        : state.yishuState === "sighing"
          ? "深呼吸中"
          : state.theme.label;
  const label = `YishuPulse · ${stateLabel}`;
  const cFree = Number.isInteger(state.cFree) ? `${state.cFree}` : state.cFree.toFixed(1);
  const gpuText = state.gpu == null ? "--" : `${state.gpu}`;
  const sub = `   ·   CPU ${state.cpu}%   ·   内存 ${state.ram}%   ·   GPU ${gpuText}%   ·   C盘余 ${cFree}G   ·   Alt+Shift+Y 随时说句话打开应用`;

  ctx.save();
  const labelFont = '600 12px "Microsoft YaHei UI", "Microsoft YaHei", sans-serif';
  const subFont = '11.5px "Microsoft YaHei UI", "Microsoft YaHei", sans-serif';
  ctx.font = labelFont;
  const labelW = ctx.measureText(label).width;
  ctx.font = subFont;
  const subW = ctx.measureText(sub).width;
  const total = labelW + subW + 28;
  const left = w / 2 - total / 2;

  ctx.fillStyle = "rgba(8, 15, 30, 0.282)";
  roundedRect(ctx, left, pillCenterY - pillH / 2, total, pillH, 14);
  ctx.fill();

  ctx.textBaseline = "middle";
  ctx.textAlign = "left";
  ctx.font = labelFont;
  ctx.fillStyle = "rgba(226, 232, 240, 0.882)";
  ctx.fillText(label, left + 14, pillCenterY + 0.5);
  ctx.font = subFont;
  ctx.fillStyle = "rgba(148, 163, 184, 0.706)";
  ctx.fillText(sub, left + 14 + labelW, pillCenterY + 0.5);
  ctx.restore();
}

function drawWave(
  ctx: CanvasRenderingContext2D,
  w: number,
  centerY: number,
  state: SceneState,
): void {
  const steps = 56;
  const amp = 3.5 + 7.5 * (0.25 + 0.75 * state.b) + Math.min(50, state.cpu) / 14;
  const startX = w / 2 - WAVE_WIDTH / 2;

  ctx.save();
  ctx.globalAlpha = 0.65;
  ctx.strokeStyle = rgba(state.theme.rgb, 185 / 255);
  ctx.lineWidth = 1.4;
  ctx.lineJoin = "round";
  ctx.beginPath();
  for (let i = 0; i <= steps; i++) {
    const nx = i / steps;
    const env = Math.pow(Math.sin(nx * Math.PI), 1.4);
    const val = Math.sin(nx * 4 * Math.PI - state.waveScroll * 0.9);
    const x = startX + nx * WAVE_WIDTH;
    const y = centerY - val * env * amp;
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.stroke();
  ctx.restore();
}

function roundedRect(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  radius: number,
): void {
  const r = Math.min(radius, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + r, y);
  ctx.arcTo(x + w, y, x + w, y + h, r);
  ctx.arcTo(x + w, y + h, x, y + h, r);
  ctx.arcTo(x, y + h, x, y, r);
  ctx.arcTo(x, y, x + w, y, r);
  ctx.closePath();
}

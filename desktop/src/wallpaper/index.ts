// 壁纸窗口入口：加载显示器布局与原壁纸，驱动 90ms 定步呼吸 + rAF 绘制。

import { convertFileSrc, invoke } from "@tauri-apps/api/core";

import { BreathState, BREATH_STEP_SEC, breathValue } from "../shared/breath";
import { fetchTelemetry, pickTheme } from "../shared/telemetry";
import { DEFAULT_THEME, THEMES } from "../shared/themes";
import { fetchYishuState, type YishuState } from "../shared/yishu-state";
import { loadPanels, type Panel } from "./panels";
import { createMotes, drawScene, stepMotes, type Mote } from "./scene";

interface WallpaperInfo {
  wallpaper_path: string | null;
}

function loadImage(src: string): Promise<HTMLImageElement> {
  return new Promise((resolve, reject) => {
    const img = new Image();
    img.onload = () => resolve(img);
    img.onerror = () => reject(new Error(`图片加载失败: ${src}`));
    img.src = src;
  });
}

export async function renderWallpaper(): Promise<void> {
  document.body.classList.add("wallpaper");

  const canvas = document.createElement("canvas");
  canvas.id = "breath";
  document.body.appendChild(canvas);
  const ctx = canvas.getContext("2d");
  if (!ctx) return;

  let width = window.innerWidth;
  let height = window.innerHeight;
  const dpr = window.devicePixelRatio || 1;
  const resize = (): void => {
    width = window.innerWidth;
    height = window.innerHeight;
    canvas.width = Math.max(1, Math.round(width * dpr));
    canvas.height = Math.max(1, Math.round(height * dpr));
    canvas.style.width = `${width}px`;
    canvas.style.height = `${height}px`;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  };
  resize();
  window.addEventListener("resize", resize);

  let panels: Panel[];
  try {
    panels = await loadPanels();
  } catch (e) {
    console.warn("wallpaper: 显示器信息获取失败，退化为单面板", e);
    panels = [{ x: 0, y: 0, w: width, h: height, primary: true }];
  }
  const primary = panels.find((p) => p.primary) ?? panels[0];

  let wallpaper: HTMLImageElement | null = null;
  try {
    const info = await invoke<WallpaperInfo>("wallpaper_info");
    if (info.wallpaper_path) {
      wallpaper = await loadImage(convertFileSrc(info.wallpaper_path));
    }
  } catch (e) {
    console.warn("wallpaper: 原壁纸加载失败，使用纯深空底", e);
  }

  let theme = DEFAULT_THEME;
  let cpu = 0;
  let ram = 0;
  let cFree = 0;
  let gpu: number | null = null;
  let blend = true;
  let alien = true;
  const breath = new BreathState(theme.period);
  const motes: Mote[] = createMotes(primary);
  let b = breathValue(breath.phase);

  const syncTelemetry = async (): Promise<void> => {
    try {
      const t = await fetchTelemetry();
      cpu = t.cpu;
      ram = t.ram;
      cFree = t.c_free;
      gpu = t.gpu;
      blend = t.blend;
      alien = t.alien;
      theme = pickTheme(cpu);
      breath.targetPeriod = theme.period;
    } catch (e) {
      console.warn("wallpaper: 遥测获取失败", e);
    }
  };
  void syncTelemetry();
  window.setInterval(syncTelemetry, 2000);

  // 奕舒状态：卡片思考/回答/深呼吸时，整张壁纸跟着表演
  let yishuState: YishuState = "idle";
  const syncState = async (): Promise<void> => {
    try {
      yishuState = await fetchYishuState();
    } catch {
      // 状态命令失败时保持 idle，不打断呼吸
    }
  };
  void syncState();
  window.setInterval(syncState, 250);

  // 随机眨眼
  let nextBlinkAt = performance.now() + 3000 + Math.random() * 4000;
  let blinkStartedAt = -10000;

  let last = performance.now();
  let acc = 0;
  let running = true;

  const frame = (now: number): void => {
    if (!running) return;
    acc += (now - last) / 1000;
    last = now;
    // 最多补 20 步（1.8s），系统休眠唤醒后不至于追帧卡顿
    let steps = 0;
    while (acc >= BREATH_STEP_SEC && steps < 20) {
      acc -= BREATH_STEP_SEC;
      b = breath.step(cpu);
      stepMotes(motes);
      steps++;
    }

    if (now >= nextBlinkAt) {
      blinkStartedAt = now;
      nextBlinkAt = now + 3000 + Math.random() * 5000;
    }
    const blinkT = (now - blinkStartedAt) / 160;
    const blink = blinkT >= 0 && blinkT <= 1 ? 1 - Math.sin(blinkT * Math.PI) : 1;

    const activeTheme = yishuState === "sighing" ? THEMES.sigh : theme;
    breath.targetPeriod =
      yishuState === "thinking"
        ? 2.2
        : yishuState === "speaking"
          ? 3.0
          : yishuState === "sighing"
            ? 6.0
            : theme.period;
    const talk =
      yishuState === "speaking" ? Math.abs(Math.sin(breath.talkPhase * 8)) : 0;

    drawScene(ctx, width, height, panels, {
      theme: activeTheme,
      b,
      phase: breath.phase,
      waveScroll: breath.waveScroll,
      talk,
      cpu,
      ram,
      cFree,
      gpu,
      blend,
      alien,
      yishuState,
      blink,
      nowMs: now,
      wallpaper,
      motes,
    });
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);

  window.addEventListener("beforeunload", () => {
    running = false;
  });
}

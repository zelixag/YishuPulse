// 显示器分面板：旧版在一个铺满虚拟屏的窗口里，按每块屏幕的矩形裁切绘制。
// 这里拿 Tauri 的物理像素矩形，除以窗口 DPR 换成 CSS 像素坐标。

import { availableMonitors, primaryMonitor } from "@tauri-apps/api/window";

export interface Panel {
  x: number;
  y: number;
  w: number;
  h: number;
  primary: boolean;
}

export async function loadPanels(): Promise<Panel[]> {
  const monitors = await availableMonitors();
  if (monitors.length === 0) {
    return [{ x: 0, y: 0, w: window.innerWidth, h: window.innerHeight, primary: true }];
  }
  const primary = await primaryMonitor();
  const dpr = window.devicePixelRatio || 1;
  const minX = Math.min(...monitors.map((m) => m.position.x));
  const minY = Math.min(...monitors.map((m) => m.position.y));

  return monitors.map((m, index) => ({
    x: (m.position.x - minX) / dpr,
    y: (m.position.y - minY) / dpr,
    w: m.size.width / dpr,
    h: m.size.height / dpr,
    primary: primary ? m.name === primary.name : index === 0,
  }));
}

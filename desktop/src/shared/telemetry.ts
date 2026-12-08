// 前后端共享的遥测/系统命令封装，以及旧版 Update-Telemetry 的主题选择逻辑。

import { invoke } from "@tauri-apps/api/core";

import { THEMES, type Theme } from "./themes";

export interface Telemetry {
  cpu: number;
  ram: number;
  c_free: number;
  /** NVIDIA GPU 使用率；无 nvidia-smi 时为 null */
  gpu: number | null;
  /** true=原壁纸 36% 融合，false=纯净深空（托盘可切换） */
  blend: boolean;
  /** 桌面中央外星人是否显示（托盘可切换） */
  alien: boolean;
}

export interface WorkArea {
  x: number;
  y: number;
  width: number;
  height: number;
}

export async function fetchTelemetry(): Promise<Telemetry> {
  return invoke<Telemetry>("telemetry");
}

export async function fetchWorkArea(): Promise<WorkArea> {
  return invoke<WorkArea>("work_area");
}

export async function fetchDigest(): Promise<string | null> {
  return invoke<string | null>("digest_line");
}

export async function startMetabolize(): Promise<void> {
  await invoke("start_metabolize");
}

export async function openArchive(): Promise<void> {
  await invoke("open_archive");
}

export async function openLog(): Promise<void> {
  await invoke("open_log");
}

/**
 * 旧版 Update-Telemetry 的主题选择（先移植 CPU/时段部分）。
 * sigh / care / clean / recovered 依赖点击、专注时长与代谢状态，后续在 M4/M5 补。
 */
export function pickTheme(cpu: number, now = new Date()): Theme {
  if (cpu >= 65) return THEMES.high;
  if (cpu >= 25) return THEMES.focus;
  const hm = now.getHours() * 100 + now.getMinutes();
  if (hm >= 2230 || hm < 600) return THEMES.night;
  if (hm >= 1830) return THEMES.dusk;
  if (hm < 1030) return THEMES.dawn;
  return THEMES.calm;
}

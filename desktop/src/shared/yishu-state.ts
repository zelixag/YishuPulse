// 卡片与壁纸共享的奕舒状态。Rust 侧负责自动回落，避免卡片隐藏后状态卡死。

import { invoke } from "@tauri-apps/api/core";

export type YishuState = "idle" | "thinking" | "speaking" | "sighing";

export async function fetchYishuState(): Promise<YishuState> {
  return invoke<YishuState>("yishu_state");
}

export function pushYishuState(state: YishuState): void {
  void invoke("set_yishu_state", { state }).catch((e) =>
    console.warn("yishu: 状态同步失败", e),
  );
}

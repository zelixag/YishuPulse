// 主题色板：逐项照搬旧版 YishuPulse.ps1 的 Set-ThemePalette 调用参数。
// 壁纸只用到 rgb/label/period；badge 字段留给卡片复用。

export interface Theme {
  key: string;
  rgb: [number, number, number];
  badgeBg: string;
  badgeFg: string;
  label: string;
  /** 目标呼吸周期（秒），与旧版 $script:targetPeriodSec 一致 */
  period: number;
}

export const THEMES = {
  sigh: { key: "sigh", rgb: [45, 212, 191], badgeBg: "#242DD4BF", badgeFg: "#5EEAD4", label: "深呼吸中", period: 6.0 },
  high: { key: "high", rgb: [245, 158, 11], badgeBg: "#26F59E0B", badgeFg: "#FCD34D", label: "全力奔跑", period: 1.9 },
  focus: { key: "focus", rgb: [129, 140, 248], badgeBg: "#24818CF8", badgeFg: "#C7D2FE", label: "专注同频", period: 2.9 },
  care: { key: "care", rgb: [251, 191, 36], badgeBg: "#24FBBF24", badgeFg: "#FDE68A", label: "歇一歇吧", period: 5.0 },
  night: { key: "night", rgb: [96, 165, 250], badgeBg: "#2260A5FA", badgeFg: "#93C5FD", label: "夜色静养", period: 5.2 },
  dusk: { key: "dusk", rgb: [167, 139, 250], badgeBg: "#22A78BFA", badgeFg: "#DDD6FE", label: "暮色舒缓", period: 4.6 },
  dawn: { key: "dawn", rgb: [34, 211, 238], badgeBg: "#2222D3EE", badgeFg: "#67E8F9", label: "晨光吐息", period: 4.2 },
  calm: { key: "calm", rgb: [56, 189, 248], badgeBg: "#2238BDF8", badgeFg: "#7DD3FC", label: "平静吐息", period: 4.4 },
  clean: { key: "clean", rgb: [52, 211, 153], badgeBg: "#2434D399", badgeFg: "#6EE7B7", label: "新陈代谢", period: 2.1 },
  recovered: { key: "recovered", rgb: [52, 211, 153], badgeBg: "#2434D399", badgeFg: "#6EE7B7", label: "元气恢复", period: 2.1 },
} satisfies Record<string, Theme>;

export type ThemeKey = keyof typeof THEMES;

export const DEFAULT_THEME: Theme = THEMES.calm;

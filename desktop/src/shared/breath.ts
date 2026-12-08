// 呼吸节律：与旧版 Step-BreathFrame 逐项一致。
// 旧版由 90ms DispatcherTimer 驱动；这里用定步累加器复刻同一时间轴，
// 渲染帧率可以更高，但状态推进仍是 90ms 一步。

export const BREATH_STEP_SEC = 0.09;

/** 非对称呼吸：38% 吸气 / 8% 保持 / 54% 呼气，返回 0..1。 */
export function breathValue(phase: number): number {
  const p = ((phase % 1) + 1) % 1;
  if (p < 0.38) {
    const t = p / 0.38;
    return Math.pow(Math.sin(t * (Math.PI / 2)), 1.35);
  }
  if (p < 0.46) return 1;
  const t = (p - 0.46) / 0.54;
  return 0.5 * (1 + Math.cos(t * Math.PI));
}

export class BreathState {
  phase = 0;
  currentPeriod = 4.6;
  targetPeriod = 4.6;
  waveScroll = 0;
  talkPhase = 0;

  constructor(period: number) {
    this.targetPeriod = period;
  }

  /** 推进一个 90ms 步，返回当前呼吸系数 b（0..1）。 */
  step(cpuPercent = 0): number {
    this.talkPhase += BREATH_STEP_SEC;
    this.currentPeriod += (this.targetPeriod - this.currentPeriod) * 0.08;
    this.phase += BREATH_STEP_SEC / this.currentPeriod;
    if (this.phase >= 1) this.phase -= 1;
    this.waveScroll += 0.24 + Math.min(100, cpuPercent) / 220;
    return breathValue(this.phase);
  }
}

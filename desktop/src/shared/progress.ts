// 进度视图的公共零件：阶段列表渲染 + 轮询器。
// cleanup / migrate 是两个独立窗口，但共用同一套阶段进度交互，避免各写一遍。

export interface StageProgress {
  stage_index: number;
  done: boolean;
  error: string | null;
}

/** 渲染「已完成 / 当前 / 待处理」的阶段列表。 */
export function renderStageSteps(
  container: HTMLElement,
  stages: readonly string[],
  labels: Record<string, string>,
  progress: StageProgress,
): void {
  container.replaceChildren();
  stages.forEach((stage, index) => {
    const step = document.createElement("li");
    step.className = "progress-step";
    if (progress.done || index < progress.stage_index) {
      step.classList.add("done");
    } else if (!progress.error && index === progress.stage_index) {
      step.classList.add("current");
    }
    step.textContent = labels[stage] || stage;
    container.appendChild(step);
  });
}

export interface ProgressPoller {
  start: () => void;
  stop: () => void;
}

/** 轮询进度源；tick 返回 false 表示结束。窗口关闭/结果到达时调用 stop()。 */
export function createProgressPoller(
  tick: () => Promise<boolean>,
  intervalMs = 500,
  retryMs = 800,
): ProgressPoller {
  let timer: number | undefined;
  let generation = 0;

  const stop = (): void => {
    generation += 1;
    if (timer !== undefined) {
      window.clearTimeout(timer);
      timer = undefined;
    }
  };

  const run = (id: number): void => {
    void (async () => {
      if (id !== generation) return;
      try {
        const keepGoing = await tick();
        if (id !== generation) return;
        if (!keepGoing) return;
        timer = window.setTimeout(() => run(id), intervalMs);
      } catch {
        if (id !== generation) return;
        timer = window.setTimeout(() => run(id), retryMs);
      }
    })();
  };

  return {
    start(): void {
      stop();
      const id = generation;
      timer = window.setTimeout(() => run(id), 150);
    },
    stop,
  };
}

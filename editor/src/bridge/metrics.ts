// Keystroke latency instruments. For every trusted keydown and beforeinput event the event's timeStamp is
// recorded and three latencies are derived:
// - eventTiming: the browser's Event Timing entry for that event, whose duration runs from the event's timeStamp
//   to the next paint after its handlers (W3C Event Timing; rounded to 8 ms, and only entries of 16 ms or more
//   are reported, so a latency under 16 ms is counted without its value). Used when the engine supports it.
// - afterRender: performance.now() in a task posted from the next requestAnimationFrame callback. That task runs
//   after the frame's rendering update (style, layout, paint recording) on the main thread; it does not include
//   compositing or display.
// - rafProxy: performance.now() in the next requestAnimationFrame callback itself, before that frame renders.
//   This is a lower bound, not a paint measure.
// A composition produces one sample per beforeinput, never one per composition event.
export interface KeystrokeMetrics {
  samples: number;
  p50: number;
  p95: number;
  max: number;
}

export interface EventTimingMetrics {
  supported: boolean;
  // keydown and beforeinput events seen by the meter, and how many of them had an entry (16 ms or more)
  events: number;
  reported: number;
  p50: number;
  p95: number;
  max: number;
  // true when the percentile falls among the unreported events: the value is then 16, an upper bound
  p50IsUpperBound: boolean;
  p95IsUpperBound: boolean;
}

export interface KeystrokeReport {
  // the measure the go/no-go uses: eventTiming when supported, otherwise afterRender
  primary: KeystrokeMetrics & { source: 'eventTiming' | 'afterRender' };
  eventTiming: EventTimingMetrics;
  afterRender: KeystrokeMetrics;
  rafProxy: KeystrokeMetrics;
}

const MEASURED = new Set(['keydown', 'beforeinput']);
export const EVENT_TIMING_THRESHOLD = 16;

// nearest-rank percentile of an ascending list
export function percentile(sorted: readonly number[], p: number): number {
  if (sorted.length === 0) return 0;
  const rank = Math.ceil((p / 100) * sorted.length);
  return sorted[Math.min(sorted.length, Math.max(1, rank)) - 1]!;
}

export function summarize(samples: readonly number[]): KeystrokeMetrics {
  const sorted = [...samples].sort((a, b) => a - b);
  return {
    samples: sorted.length,
    p50: percentile(sorted, 50),
    p95: percentile(sorted, 95),
    max: sorted.length ? sorted[sorted.length - 1]! : 0,
  };
}

// Percentiles over `events` latencies of which only `reported` (all >= threshold) are known; the rest are below it.
export function summarizeEventTiming(events: number, reported: readonly number[], supported: boolean): EventTimingMetrics {
  const known = [...reported].sort((a, b) => a - b).slice(-events);
  const unknown = Math.max(0, events - known.length);
  const at = (p: number): [number, boolean] => {
    if (events === 0) return [0, false];
    const rank = Math.min(events, Math.max(1, Math.ceil((p / 100) * events)));
    return rank <= unknown ? [EVENT_TIMING_THRESHOLD, true] : [known[rank - unknown - 1]!, false];
  };
  const [p50, p50IsUpperBound] = at(50);
  const [p95, p95IsUpperBound] = at(95);
  const max = known.length ? known[known.length - 1]! : unknown ? EVENT_TIMING_THRESHOLD : 0;
  return { supported, events, reported: known.length, p50, p95, max, p50IsUpperBound, p95IsUpperBound };
}

type Schedule = (callback: () => void) => void;
// a task: runs after the current task and, when posted from a requestAnimationFrame callback, after that frame's
// rendering update
function postTask(callback: () => void): void {
  const channel = new MessageChannel();
  channel.port1.onmessage = () => {
    channel.port1.close();
    callback();
  };
  channel.port2.postMessage(null);
}

export function afterNextRender(callback: () => void): void {
  requestAnimationFrame(() => postTask(callback));
}

interface EventTimingSource {
  supported: boolean;
  observe(onEntry: (name: string, duration: number) => void): () => void;
}

function browserEventTiming(): EventTimingSource {
  const supported =
    typeof PerformanceObserver !== 'undefined' && (PerformanceObserver.supportedEntryTypes ?? []).includes('event');
  return {
    supported,
    observe(onEntry) {
      if (!supported) return () => {};
      const observer = new PerformanceObserver((list) => {
        for (const entry of list.getEntries()) onEntry(entry.name, entry.duration);
      });
      observer.observe({ type: 'event', durationThreshold: EVENT_TIMING_THRESHOLD, buffered: false } as PerformanceObserverInit);
      return () => observer.disconnect();
    },
  };
}

export class KeystrokeMeter {
  private raf: number[] = [];
  private rendered: number[] = [];
  private timings: number[] = [];
  private events = 0;
  private pending: number[] = [];
  private scheduled = false;
  private readonly stopTiming: () => void;
  private readonly timingSupported: boolean;

  constructor(
    private readonly target: EventTarget,
    private readonly now: () => number = () => performance.now(),
    private readonly frame: Schedule = (callback) => {
      requestAnimationFrame(callback);
    },
    private readonly afterRender: Schedule = postTask,
    timing: EventTimingSource = browserEventTiming(),
  ) {
    // capture, so the stamp is taken before anything in the page can stop the event
    for (const type of MEASURED) target.addEventListener(type, this.onEvent, true);
    this.timingSupported = timing.supported;
    this.stopTiming = timing.observe((name, duration) => {
      if (MEASURED.has(name)) this.timings.push(duration);
    });
  }

  private readonly onEvent = (event: Event): void => {
    if (!event.isTrusted) return;
    this.events++;
    this.pending.push(event.timeStamp);
    if (this.scheduled) return;
    this.scheduled = true;
    this.frame(this.onFrame);
  };

  // in the frame callback: the proxy samples now, the after-render samples in a task posted from here
  private readonly onFrame = (): void => {
    this.scheduled = false;
    const stamps = this.pending;
    this.pending = [];
    const now = this.now();
    for (const stamp of stamps) this.raf.push(Math.max(0, now - stamp));
    this.afterRender(() => {
      const done = this.now();
      for (const stamp of stamps) this.rendered.push(Math.max(0, done - stamp));
    });
  };

  report(): KeystrokeReport {
    const eventTiming = summarizeEventTiming(this.events, this.timings, this.timingSupported);
    const afterRender = summarize(this.rendered);
    const primary =
      this.timingSupported && eventTiming.events > 0
        ? {
            source: 'eventTiming' as const,
            samples: eventTiming.events,
            p50: eventTiming.p50,
            p95: eventTiming.p95,
            max: eventTiming.max,
          }
        : { source: 'afterRender' as const, ...afterRender };
    return { primary, eventTiming, afterRender, rafProxy: summarize(this.raf) };
  }

  reset(): void {
    this.raf = [];
    this.rendered = [];
    this.timings = [];
    this.events = 0;
    this.pending = [];
  }

  dispose(): void {
    for (const type of MEASURED) this.target.removeEventListener(type, this.onEvent, true);
    this.stopTiming();
  }
}

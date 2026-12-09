import { describe, expect, it } from 'vitest';
import { KeystrokeMeter, percentile, summarize, summarizeEventTiming } from './metrics';

function trusted(target: EventTarget, type: string, timeStamp: number): void {
  const event = new Event(type);
  // a script cannot make a trusted event, so stand one in
  Object.defineProperty(event, 'isTrusted', { value: true });
  Object.defineProperty(event, 'timeStamp', { value: timeStamp });
  target.dispatchEvent(event);
}

describe('keystroke metrics', () => {
  it('takes the nearest-rank percentile', () => {
    const samples = Array.from({ length: 100 }, (_, i) => i + 1);
    expect(percentile(samples, 50)).toBe(50);
    expect(percentile(samples, 95)).toBe(95);
    expect(summarize([5, 1, 9, 3])).toEqual({ samples: 4, p50: 3, p95: 9, max: 9 });
    expect(summarize([])).toEqual({ samples: 0, p50: 0, p95: 0, max: 0 });
  });

  it('counts unreported Event Timing entries as below the threshold', () => {
    // 100 events, 4 reported: p95 (rank 95) falls among the 96 unreported, so it is the 16 ms upper bound
    const few = summarizeEventTiming(100, [24, 40, 16, 32], true);
    expect(few).toMatchObject({ events: 100, reported: 4, p50: 16, p50IsUpperBound: true, p95: 16, p95IsUpperBound: true, max: 40 });
    // 100 events, 10 reported: rank 95 is the 5th of the 10 known values
    const many = summarizeEventTiming(100, [16, 16, 24, 24, 32, 32, 40, 40, 48, 56], true);
    expect(many).toMatchObject({ p95: 32, p95IsUpperBound: false, max: 56 });
  });

  it('samples each trusted event in the frame callback and again after the frame renders', () => {
    const target = new EventTarget();
    const frames: Array<() => void> = [];
    const rendered: Array<() => void> = [];
    let now = 1000;
    const meter = new KeystrokeMeter(
      target,
      () => now,
      (callback) => frames.push(callback),
      (callback) => rendered.push(callback),
      { supported: false, observe: () => () => {} },
    );
    target.dispatchEvent(new Event('keydown'));
    expect(frames).toHaveLength(0);
    trusted(target, 'keydown', 990);
    trusted(target, 'beforeinput', 992);
    expect(frames).toHaveLength(1);
    now = 1016;
    frames.shift()!();
    now = 1030;
    rendered.shift()!();
    const report = meter.report();
    expect(report.rafProxy).toEqual({ samples: 2, p50: 24, p95: 26, max: 26 });
    expect(report.afterRender).toEqual({ samples: 2, p50: 38, p95: 40, max: 40 });
    expect(report.primary).toEqual({ source: 'afterRender', samples: 2, p50: 38, p95: 40, max: 40 });
    meter.reset();
    expect(meter.report().afterRender.samples).toBe(0);
  });

  it('uses Event Timing as the primary measure when the engine reports it', () => {
    const target = new EventTarget();
    let emit: (name: string, duration: number) => void = () => {};
    const meter = new KeystrokeMeter(target, () => 0, () => {}, () => {}, {
      supported: true,
      observe: (onEntry) => {
        emit = onEntry;
        return () => {};
      },
    });
    for (let i = 0; i < 20; i++) trusted(target, i % 2 ? 'beforeinput' : 'keydown', i);
    emit('keydown', 48);
    emit('pointerdown', 200);
    const { primary, eventTiming } = meter.report();
    expect(eventTiming).toMatchObject({ supported: true, events: 20, reported: 1, max: 48 });
    expect(primary).toMatchObject({ source: 'eventTiming', samples: 20, p95: 16 });
  });
});

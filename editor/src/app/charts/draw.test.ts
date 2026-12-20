// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { drawChart } from './draw';
import type { ChartSpec, ChartSpecPoint } from './spec';
import { charts } from './testkit';

vi.mock('./echarts', async () => {
  const { fakeEcharts } = await import('./testkit');
  return fakeEcharts();
});

const root = document.documentElement;
const pt = (label: string, value: number, extra: Partial<ChartSpecPoint> = {}): ChartSpecPoint => ({ key: label, label, value, ...extra });
const column = (extra: Partial<ChartSpec> = {}): ChartSpec => ({
  kind: 'column', series: [{ name: 'Count', points: [pt('A', 3, { rows: ['r1'] }), pt('B', 5, { rows: ['r2', 'r3'] }), pt('C', 1)] }], ...extra,
});
let target: HTMLElement;
let dispose: (() => void) | undefined;
const ready = (count = 1) => vi.waitFor(() => expect(charts).toHaveLength(count));
const draw = (spec: ChartSpec, onOpen?: (point: ChartSpecPoint) => void) => {
  dispose = drawChart(target, spec, { onOpen, ko: false });
  return dispose;
};

beforeEach(() => {
  charts.length = 0;
  target = document.createElement('div');
  document.body.append(target);
  root.style.setProperty('--surface-page', '#fff');
  root.style.setProperty('--c-blue-text', 'rgb(59 98 140)');
});
afterEach(() => {
  dispose?.();
  dispose = undefined;
  vi.useRealTimers();
  target.remove();
  root.removeAttribute('style');
  root.removeAttribute('data-reduced-motion');
});

describe('mounting', () => {
  it('mounts one instance on the target, draws the option and describes it for a screen reader', async () => {
    draw(column({ title: 'Sales' }));
    await ready();
    expect(charts[0]!.options).toHaveLength(1);
    expect(charts[0]!.last().series[0].type).toBe('bar');
    expect(target.querySelector('.chart-plot')?.getAttribute('role')).toBe('img');
    expect(target.querySelector<HTMLElement>('.chart-plot')!.style.height).toBe('280px');
  });

  it('disposes the instance and empties the target, and draws nothing when disposed before the library arrived', async () => {
    const stop = draw(column());
    await ready();
    stop();
    expect(charts[0]!.disposed).toBe(true);
    expect(target.childElementCount).toBe(0);
    dispose = undefined;
    const early = drawChart(target, column(), { ko: false });
    early();
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(charts).toHaveLength(1);
  });

  it('resizes the instance with its element', async () => {
    const sizes: Array<() => void> = [];
    vi.stubGlobal('ResizeObserver', class { constructor(callback: () => void) { sizes.push(callback); } observe() {} disconnect() {} });
    draw(column());
    await ready();
    sizes[0]!();
    expect(charts[0]!.resizes).toBe(1);
    vi.unstubAllGlobals();
  });

  it('draws a cloud as words and never loads the library', async () => {
    const opened: string[] = [];
    draw({ kind: 'cloud', series: [{ name: '', points: [pt('big', 10, { rows: ['r1'] }), pt('small', 1), pt('mid', 5, { link: '[[Page]]' })] }] }, point => opened.push(point.label));
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(charts).toHaveLength(0);
    const words = [...target.querySelectorAll<HTMLElement>('.chart-word')];
    expect(words.map(word => word.tagName)).toEqual(['BUTTON', 'SPAN', 'BUTTON']);
    expect(words.map(word => parseInt(word.style.fontSize))).toEqual([36, 13, Math.round(13 + 23 * (4 / 9))]);
    words[2]!.click();
    words[1]!.click();
    expect(opened).toEqual(['mid']);
  });
});

describe('clicks', () => {
  it('calls onOpen with the point of a click, and only on a click', async () => {
    const onOpen = vi.fn();
    const spec = column();
    draw(spec, onOpen);
    await ready();
    expect(onOpen).not.toHaveBeenCalled();
    const second = spec.series[0]!.points[1]!;
    charts[0]!.click({ data: { p: second } });
    expect(onOpen).toHaveBeenCalledExactlyOnceWith(second);
    charts[0]!.click({ data: undefined });
    expect(onOpen).toHaveBeenCalledTimes(1);
  });

  it('opens the point of a radar axis name', async () => {
    const onOpen = vi.fn();
    const spec: ChartSpec = { kind: 'radar', series: [{ name: '', points: [pt('A', 1, { rows: ['r1'] }), pt('B', 2)] }] };
    draw(spec, onOpen);
    await ready();
    charts[0]!.click({ targetType: 'axisName', name: 'B' });
    expect(onOpen).toHaveBeenCalledWith(spec.series[0]!.points[1]);
  });

  it('has nothing to open without onOpen: no click handler and no buttons', async () => {
    draw(column());
    await ready();
    expect(charts[0]!.handlers.has('click')).toBe(false);
    expect(target.querySelector('.chart-points')).toBeNull();
  });

  it('lists every point as a button that opens it, and shows its tooltip while it is focused', async () => {
    const onOpen = vi.fn();
    const spec = column();
    draw(spec, onOpen);
    await ready();
    const buttons = [...target.querySelectorAll<HTMLButtonElement>('.chart-points button')];
    expect(buttons.map(button => button.textContent)).toEqual(['A: 3', 'B: 5', 'C: 1']);
    buttons[1]!.focus();
    expect(charts[0]!.actions.at(-1)).toEqual({ type: 'showTip', seriesIndex: 0, dataIndex: 1 });
    buttons[1]!.blur();
    expect(charts[0]!.actions.at(-1)).toEqual({ type: 'hideTip' });
    buttons[1]!.click();
    expect(onOpen).toHaveBeenCalledWith(spec.series[0]!.points[1]);
  });

  it('keeps the full touch legend, total and source actions for positive donut slices', async () => {
    const media = matchMedia;
    vi.stubGlobal('matchMedia', (query: string) => query === '(pointer: coarse)' ? { matches: true } : media(query));
    try {
      const spec: ChartSpec = { kind: 'donut', series: [{ name: 'Paid', points: [
        pt('Transport', 36, { text: '$36' }), pt('Home', 420), pt('Refund', -30),
      ] }] };
      const onOpen = vi.fn();
      dispose = drawChart(target, spec, { ko: false, onOpen, sumSlices: true });
      await ready();
      expect(target.querySelector('.chart-ring-total')?.textContent).toContain('456');
      const entries = target.querySelectorAll('button');
      expect([...entries].map(entry => entry.textContent)).toEqual(['Transport: $36', 'Home: 420']);
      entries[0]!.click();
      expect(onOpen).toHaveBeenCalledWith(spec.series[0]!.points[0]);
      expect(charts[0]!.last().legend).toBeUndefined();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('needs a second tap on a touch screen: the first one only shows the tooltip', async () => {
    const onOpen = vi.fn();
    const spec = column();
    draw(spec, onOpen);
    await ready();
    const [a, b] = spec.series[0]!.points;
    target.querySelector('.chart-plot')!.dispatchEvent(Object.assign(new Event('pointerdown'), { pointerType: 'touch' }));
    charts[0]!.click({ data: { p: a } });
    expect(onOpen).not.toHaveBeenCalled();
    charts[0]!.click({ data: { p: b } });
    expect(onOpen).not.toHaveBeenCalled();
    charts[0]!.click({ data: { p: b } });
    expect(onOpen).toHaveBeenCalledExactlyOnceWith(b);
    // a mouse opens at once
    target.querySelector('.chart-plot')!.dispatchEvent(Object.assign(new Event('pointerdown'), { pointerType: 'mouse' }));
    charts[0]!.click({ data: { p: a } });
    expect(onOpen).toHaveBeenLastCalledWith(a);
  });
});

describe('animation', () => {
  it('animates for 600 milliseconds by default and for the duration the chart gives', async () => {
    draw(column());
    draw(column({ animate: { duration: 1200 } }));
    await ready(2);
    expect(charts[0]!.last()).toMatchObject({ animation: true, animationDuration: 600 });
    expect(charts[1]!.last()).toMatchObject({ animationDuration: 1200 });
  });

  it('draws without animation under reduced motion, whatever the chart gives', async () => {
    root.setAttribute('data-reduced-motion', '');
    draw(column({ animate: { duration: 1200 } }));
    await ready();
    expect(charts[0]!.last()).toMatchObject({ animation: false, animationDuration: 0 });
  });

  it('plays on its own, point by point, and a button pauses and resumes it', async () => {
    vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
    draw(column({ animate: { duration: 600, play: true } }));
    await ready();
    const lengths = () => charts[0]!.options.map(option => option.series[0].data.length);
    // it starts empty and the first step is 600 / 3 = 200 ms
    expect(lengths()).toEqual([0]);
    const button = target.querySelector<HTMLButtonElement>('.chart-play')!;
    expect(button.textContent).toBe('Pause');
    vi.advanceTimersByTime(200);
    vi.advanceTimersByTime(200);
    expect(lengths().at(-1)).toBe(2);
    button.click();
    expect(button.textContent).toBe('Play');
    vi.advanceTimersByTime(1000);
    expect(lengths().at(-1)).toBe(2);
    button.click();
    vi.advanceTimersByTime(200);
    expect(lengths().at(-1)).toBe(3);
    // it stops at the end and the button offers to play again
    expect(button.textContent).toBe('Play');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('steps one point for each press under reduced motion, and does not start by itself', async () => {
    root.setAttribute('data-reduced-motion', '');
    draw(column({ animate: { play: true } }));
    await ready();
    const button = target.querySelector<HTMLButtonElement>('.chart-play')!;
    expect(button.textContent).toBe('Next point');
    expect(charts[0]!.options).toHaveLength(1);
    expect(charts[0]!.last().series[0].data).toHaveLength(3);
    button.click();
    expect(charts[0]!.last().series[0].data).toHaveLength(1);
    button.click();
    button.click();
    expect(charts[0]!.last().series[0].data).toHaveLength(3);
    button.click();
    expect(charts[0]!.last().series[0].data).toHaveLength(1);
  });

  it('has no play button unless the chart asks for one', async () => {
    draw(column({ animate: { duration: 300 } }));
    await ready();
    expect(target.querySelector('.chart-play')).toBeNull();
  });
});

describe('the page theme', () => {
  it('draws again, without animating, when the page changes its colours', async () => {
    draw(column());
    await ready();
    expect(charts[0]!.options).toHaveLength(1);
    const before = charts[0]!.last().textStyle.color;
    root.style.setProperty('--text-2', 'rgb(1 2 3)');
    await vi.waitFor(() => expect(charts[0]!.options).toHaveLength(2));
    expect(charts[0]!.last().textStyle.color).toBe('rgb(1, 2, 3)');
    expect(charts[0]!.last().textStyle.color).not.toBe(before);
    expect(charts[0]!.last().animation).toBe(false);
  });

  it('stops watching the page once disposed', async () => {
    const stop = draw(column());
    await ready();
    stop();
    dispose = undefined;
    root.style.setProperty('--text-2', 'rgb(9 9 9)');
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(charts[0]!.options).toHaveLength(1);
  });
});

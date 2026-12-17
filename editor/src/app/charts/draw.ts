// Draws a chart spec into an element: the one place both surfaces reach ECharts through. The library is a chunk of its
// own that loads when the first chart is drawn, so a page without a chart never fetches it.
import type { ECharts } from 'echarts/core';
import { drawCloud } from './cloud';
import type { ChartBlock } from '../../core/richBlocks';
import { durationOf, fromFence, isPlot, plotHeight, type ChartSpec, type ChartSpecPoint, type PlotSpec } from './spec';
import type { Built, Motion } from './option';
import type { ChartTheme } from './theme';
import './charts.css';

export interface DrawOptions {
  // called with the point a click opens; a chart without it has nothing to open
  onOpen?: (point: ChartSpecPoint) => void;
  ko: boolean;
}

// the longest list of buttons a chart offers to a keyboard; a calendar has at most a year's worth of days
const MAX_BUTTONS = 400;
const MIN_STEP = 40;
const STEP_WITHOUT_ANIMATION = 150;

export const prefersReducedMotion = (): boolean =>
  document.documentElement.hasAttribute('data-reduced-motion') || matchMedia('(prefers-reduced-motion: reduce)').matches;

function pointOfClick(spec: PlotSpec, event: { data?: unknown; targetType?: string; name?: string }): ChartSpecPoint | undefined {
  const own = (event.data as { p?: ChartSpecPoint } | undefined)?.p;
  // the names of a radar's axes are its points
  if (!own && event.targetType === 'axisName') return spec.series[0]?.points.find(point => point.label === event.name);
  return own;
}

// a fence's chart: its points come from the page's table or database, and a point opens nothing yet
export const drawFence = (target: HTMLElement, block: ChartBlock, points: readonly { label: string; value: number }[], ko: boolean): (() => void) =>
  drawChart(target, fromFence(block, points), { ko });

export function drawChart(target: HTMLElement, spec: ChartSpec, { onOpen, ko }: DrawOptions): () => void {
  if (!isPlot(spec)) return drawCloud(target, spec, { onOpen });
  const plot = document.createElement('div');
  plot.className = 'chart-plot';
  plot.setAttribute('role', 'img');
  // the room the chart will take, so the page does not move when the library arrives
  plot.style.height = `${plotHeight(spec)}px`;
  target.replaceChildren(plot);

  let chart: ECharts | undefined;
  let disposed = false;
  let theme: ChartTheme;
  let build: (spec: PlotSpec, theme: ChartTheme, motion: Motion) => Built;
  let shown: number | undefined;
  let total = 0;
  let timer: ReturnType<typeof setInterval> | undefined;
  const reduced = prefersReducedMotion();

  function render(animated: boolean, update = false) {
    const built = build(spec as PlotSpec, theme, { duration: animated ? durationOf(spec.animate, reduced) : 0, ko, shown });
    total = built.total;
    chart!.setOption(built.option, update ? { replaceMerge: ['series'] } : { notMerge: true });
    return built;
  }

  // the controls
  let play: HTMLButtonElement | undefined;
  const syncPlay = () => {
    if (!play) return;
    const label = reduced ? (ko ? '다음 점' : 'Next point') : timer ? (ko ? '일시정지' : 'Pause') : (ko ? '재생' : 'Play');
    play.textContent = label;
    play.setAttribute('aria-label', label);
  };
  const stop = () => {
    clearInterval(timer);
    timer = undefined;
    syncPlay();
  };
  const show = (count: number) => {
    shown = count;
    render(true, true);
  };
  const start = () => {
    if (shown === undefined || shown >= total) show(0);
    const step = spec.animate?.duration === 0 ? STEP_WITHOUT_ANIMATION : Math.max(MIN_STEP, durationOf(spec.animate, false) / Math.max(1, total));
    timer = setInterval(() => {
      show(shown! + 1);
      if (shown! >= total) stop();
    }, step);
    syncPlay();
  };
  if (spec.animate?.play) {
    play = document.createElement('button');
    play.type = 'button';
    play.className = 'chart-play';
    play.addEventListener('click', () => {
      if (reduced) show(shown === undefined || shown >= total ? 1 : shown + 1);
      else if (timer) stop();
      else start();
    });
    target.append(play);
    syncPlay();
  }

  const resize = new ResizeObserver(() => chart?.resize());
  resize.observe(plot);
  let stopWatching: (() => void) | undefined;

  import('./echarts').then(({ buildOption, createChart, onThemeChange, readTheme }) => {
    if (disposed) return;
    build = buildOption;
    theme = readTheme();
    stopWatching = onThemeChange(() => {
      theme = readTheme();
      render(false);
    });
    chart = createChart(plot);
    // a chart that plays on its own starts empty
    if (spec.animate?.play && !reduced) shown = 0;
    const built = render(true);
    if (onOpen) {
      // a touch needs two taps: the first shows the tooltip, the second opens
      let touched = false;
      let armed: ChartSpecPoint | undefined;
      plot.addEventListener('pointerdown', event => { touched = event.pointerType === 'touch'; });
      chart.on('click', event => {
        const point = pointOfClick(spec as PlotSpec, event as { data?: unknown; targetType?: string; name?: string });
        if (!point) return;
        if (touched && armed !== point) { armed = point; return; }
        armed = undefined;
        onOpen(point);
      });
      // the same points for a keyboard and a screen reader; a focused one shows its tooltip
      const list = document.createElement('ul');
      list.className = 'chart-points';
      for (const { point, series, index } of built.targets.slice(0, MAX_BUTTONS)) {
        const item = document.createElement('li');
        const button = document.createElement('button');
        button.type = 'button';
        button.dataset.pointKey = point.key ?? '';
        button.textContent = `${point.label}: ${point.text ?? `${point.value ?? ''}${spec.unit ?? ''}`}`;
        button.addEventListener('click', () => onOpen(point));
        if (series >= 0) {
          button.addEventListener('focus', () => chart?.dispatchAction({ type: 'showTip', seriesIndex: series, dataIndex: index }));
          button.addEventListener('blur', () => chart?.dispatchAction({ type: 'hideTip' }));
        }
        item.append(button);
        list.append(item);
      }
      target.append(list);
    }
    if (spec.animate?.play && !reduced) start();
  }).catch((error: unknown) => {
    if (disposed) return;
    console.error('Could not load the chart', error);
    plot.textContent = ko ? '차트를 불러오지 못했습니다.' : 'Could not load the chart.';
  });

  return () => {
    disposed = true;
    stop();
    stopWatching?.();
    resize.disconnect();
    chart?.dispose();
    target.replaceChildren();
  };
}

// Draws a chart spec into an element: the one place both surfaces reach ECharts through. The library is a chunk of its
// own that loads when the first chart is drawn, so a page without a chart never fetches it.
import type { ECharts } from 'echarts/core';
import { drawCloud } from './cloud';
import { durationOf, isPlot, plotHeight, plotWidth, type ChartSpec, type ChartSpecPoint, type PlotSpec } from './spec';
import type { Built, Motion } from './option';
import type { ChartTheme } from './theme';
import './charts.css';

export interface DrawOptions {
  // called with the point a click opens; a chart without it has nothing to open
  onOpen?: (point: ChartSpecPoint) => void;
  ko: boolean;
  // Only additive measures have a meaningful total. Never sum averages or percentages.
  sumSlices?: boolean;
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

export function drawChart(target: HTMLElement, spec: ChartSpec, { onOpen, ko, sumSlices }: DrawOptions): () => void {
  if (!isPlot(spec)) return drawCloud(target, spec, { onOpen });
  const plot = document.createElement('div');
  plot.className = 'chart-plot';
  plot.setAttribute('role', 'img');
  // the room the chart will take, so the page does not move when the library arrives
  plot.style.height = `${plotHeight(spec)}px`;
  // a calendar wider than its block keeps square cells and scrolls sideways
  const width = plotWidth(spec);
  if (width) plot.style.minWidth = `${width}px`;
  const scroll = document.createElement('div');
  scroll.className = 'chart-scroll';
  scroll.append(plot);
  target.replaceChildren(scroll);

  let chart: ECharts | undefined;
  let disposed = false;
  let theme: ChartTheme;
  let build: (spec: PlotSpec, theme: ChartTheme, motion: Motion) => Built;
  let shown: number | undefined;
  let total = 0;
  let timer: ReturnType<typeof setInterval> | undefined;
  const reduced = prefersReducedMotion();
  // Let the same accessible point buttons be the visible legend on phones.
  // A paged legend inside the SVG can cut through the last amount at the pager.
  const touchLegend = (spec.kind === 'pie' || spec.kind === 'donut') && !spec.animate?.play
    && (spec.series[0]?.points.length ?? 0) <= MAX_BUTTONS && matchMedia('(pointer: coarse)').matches;
  let legend: HTMLUListElement | undefined;
  if (touchLegend) {
    scroll.classList.add('chart-ring');
    plot.style.height = '228px';
  }

  function render(animated: boolean, update = false) {
    const built = build(spec as PlotSpec, theme, { duration: animated ? durationOf(spec.animate, reduced) : 0, ko, shown });
    total = built.total;
    if (touchLegend) {
      delete built.option.legend;
      if (legend) built.targets.forEach(({ swatch }, index) => {
        (legend!.children[index] as HTMLElement).style.setProperty('--swatch', swatch!);
      });
    }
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
    }
    if (touchLegend && sumSlices && spec.kind === 'donut' && built.targets.length) {
      const sum = built.targets.reduce((amount, { point }) => amount + point.value!, 0);
      const label = sum.toLocaleString(ko ? 'ko' : 'en', { maximumSignificantDigits: 12 });
      if (Number.isFinite(sum) && label.length <= 8) {
        const center = document.createElement('span');
        center.className = 'chart-ring-total';
        center.textContent = `${ko ? '합계' : 'Total'}\n${label}`;
        scroll.append(center);
      }
    }
    if (onOpen || touchLegend) {
      legend = document.createElement('ul');
      legend.className = touchLegend ? 'chart-points chart-key' : 'chart-points';
      for (const { point, series, index, swatch } of built.targets.slice(0, MAX_BUTTONS)) {
        const item = document.createElement('li');
        if (touchLegend) item.style.setProperty('--swatch', swatch!);
        const label = `${point.label}: ${point.text ?? `${point.value ?? ''}${spec.unit ?? ''}`}`;
        if (onOpen) {
          const button = document.createElement('button');
          button.type = 'button';
          button.dataset.pointKey = point.key ?? '';
          button.textContent = label;
          button.addEventListener('click', () => onOpen(point));
          if (series >= 0) {
            button.addEventListener('focus', () => chart?.dispatchAction({ type: 'showTip', seriesIndex: series, dataIndex: index }));
            button.addEventListener('blur', () => chart?.dispatchAction({ type: 'hideTip' }));
          }
          item.append(button);
        } else item.textContent = label;
        legend.append(item);
      }
      target.append(legend);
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

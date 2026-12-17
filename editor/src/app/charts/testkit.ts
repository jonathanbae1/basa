// A stand-in for the ECharts chunk in the tests of the code that draws a chart: it keeps what `drawChart` handed it, and
// lets a test fire the events a real chart would.
import type { ChartScheme } from '../../core/model';
import type { ChartSpecPoint } from './spec';
import { buildOption } from './option';
import { onThemeChange, readTheme, type ChartTheme } from './theme';

export interface FakeDatum {
  value?: unknown;
  p?: ChartSpecPoint;
  itemStyle?: { color?: string };
  symbolSize?: number;
}

export interface FakeSeries {
  type?: string;
  name?: string;
  stack?: string;
  areaStyle?: unknown;
  radius?: string | string[];
  coordinateSystem?: string;
  calendarIndex?: number;
  data: FakeDatum[];
}

export interface FakeOption {
  series: [FakeSeries, ...FakeSeries[]];
  xAxis: { type?: string; data: string[] };
  yAxis: { type?: string; data: string[] };
  legend: { data: string[] };
  calendar: Array<{ range: string }>;
  visualMap?: unknown;
  color: string[];
  aria: { label: { description: string } };
  textStyle: { color?: string };
  animation?: boolean;
  animationDuration?: number;
  tooltip?: unknown;
}

export interface FakeChart {
  options: FakeOption[];
  handlers: Map<string, (event: unknown) => void>;
  actions: Array<Record<string, unknown>>;
  resizes: number;
  disposed: boolean;
  setOption(option: FakeOption): void;
  on(name: string, handler: (event: unknown) => void): void;
  dispatchAction(action: Record<string, unknown>): void;
  resize(): void;
  dispose(): void;
  // the option of the last draw
  last(): FakeOption;
  click(event: unknown): void;
}

export const charts: FakeChart[] = [];

export function createFake(): FakeChart {
  const chart: FakeChart = {
    options: [],
    handlers: new Map(),
    actions: [],
    resizes: 0,
    disposed: false,
    setOption(option) { chart.options.push(option); },
    on(name, handler) { chart.handlers.set(name, handler); },
    dispatchAction(action) { chart.actions.push(action); },
    resize() { chart.resizes++; },
    dispose() { chart.disposed = true; },
    last: () => chart.options[chart.options.length - 1]!,
    click: (event) => chart.handlers.get('click')?.(event),
  };
  charts.push(chart);
  return chart;
}

// what `import('./echarts')` gives in a test: the real option and theme, and a chart that records what it was told
export const fakeEcharts = () => ({ createChart: createFake, buildOption, readTheme, onThemeChange });

const ramp = (name: string) => [1, 2, 3, 4, 5].map(step => `${name}-${step}`);

export const THEME: ChartTheme = {
  text: 'text', muted: 'muted', border: 'border', background: 'background', font: '',
  colors: { blue: 'blue', orange: 'orange', green: 'green', purple: 'purple', pink: 'pink', brown: 'brown', yellow: 'yellow', red: 'red', gray: 'gray' },
  palette: ['blue', 'orange', 'green', 'purple', 'pink', 'brown', 'yellow', 'red', 'gray'],
  ramps: Object.fromEntries((['green', 'blue', 'purple', 'orange', 'red'] as ChartScheme[]).map(name => [name, ramp(name)])) as Record<ChartScheme, string[]>,
};

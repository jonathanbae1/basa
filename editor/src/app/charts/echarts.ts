import { BarChart, HeatmapChart, LineChart, PieChart, RadarChart, ScatterChart } from 'echarts/charts';
import {
  AriaComponent,
  CalendarComponent,
  GridComponent,
  LegendComponent,
  PolarComponent,
  RadarComponent,
  TooltipComponent,
  VisualMapComponent,
} from 'echarts/components';
import { init, use } from 'echarts/core';
import type { ECharts } from 'echarts/core';
import { SVGRenderer } from 'echarts/renderers';

use([
  BarChart,
  LineChart,
  PieChart,
  RadarChart,
  ScatterChart,
  HeatmapChart,
  GridComponent,
  PolarComponent,
  RadarComponent,
  CalendarComponent,
  VisualMapComponent,
  TooltipComponent,
  LegendComponent,
  AriaComponent,
  SVGRenderer,
]);

export function createChart(el: HTMLElement): ECharts {
  return init(el, undefined, { renderer: 'svg' });
}

// what `drawChart` loads with the library: the option of a spec and the page's colours, in the same chunk
export { buildOption } from './option';
export { onThemeChange, readTheme } from './theme';

import { aggregateFunctions, newView, resultType, TITLE_PROP } from '../../../core/database';
import type { AggregateFunction, ChartDef, ChartKind, DatabaseDef, PropDef } from '../../../core/model';
import { SCHEMES } from '../../charts/schemes';
import { t, type TranslationKey } from '../../i18n';
import { colorLabel } from '../../i18n/labels';
import { Popover } from '../Popover';
import { aggregateLabel } from './PropertyFormat';
import { updateView } from './actions';
import { ViewField, ViewSwitch, ZOOM_LABELS, type PanelProps } from './ViewPanels';

export const defaultChart = (database: DatabaseDef, viewId: string): ChartDef => newView('chart', database, () => viewId).chart!;

export function chartFunctions(prop: PropDef): AggregateFunction[] {
  return aggregateFunctions(resultType(prop)).filter((fn) => fn !== 'showOriginal' && fn !== 'earliest' && fn !== 'latest');
}

const KINDS: Record<ChartKind, TranslationKey> = {
  bar: 'database.chartBar', column: 'database.chartColumn', line: 'database.chartLine', donut: 'database.chartDonut',
  area: 'database.chartArea', pie: 'database.chartPie', radar: 'database.chartRadar', polar: 'database.chartPolar',
  scatter: 'database.chartScatter', bubble: 'database.chartBubble', heatmap: 'database.chartHeatmap', calendar: 'database.viewCalendar',
  cloud: 'database.chartCloud',
};
// what each kind takes besides `x` and `y`: a second grouping, stacked series, and points that are rows
const SPLITS: readonly ChartKind[] = ['bar', 'column', 'line', 'area', 'radar', 'polar', 'heatmap'];
const STACKS: readonly ChartKind[] = ['bar', 'column', 'line', 'area', 'polar'];
const isPoints = (kind: ChartKind) => kind === 'scatter' || kind === 'bubble';
const GROUPS = ['day', 'week', 'month', 'year'] as const;
const DATES = ['date', 'created', 'edited'];

const isNumber = (prop: PropDef) => resultType(prop) === 'number';
const isDate = (prop: PropDef) => DATES.includes(resultType(prop));

export function ChartPanel({ dbId, database, view, anchor, onClose }: PanelProps) {
  const chart = view.chart ?? defaultChart(database, view.id);
  const { kind } = chart;
  const property = database.properties.find((prop) => prop.id === chart.y.property);
  const xProp = database.properties.find((prop) => prop.id === chart.x);
  const numbers = database.properties.filter(isNumber);
  // a key set to undefined is a key removed from the file
  const patch = (change: { [K in keyof ChartDef]?: ChartDef[K] | undefined }) => updateView(dbId, view.id, (v) => {
    const next: Record<string, unknown> = { ...(v.chart ?? chart), ...change };
    for (const key of Object.keys(next)) if (next[key] === undefined) delete next[key];
    return { ...v, chart: next as unknown as ChartDef };
  });
  const animate = (change: NonNullable<ChartDef['animate']>) => {
    const next = { ...chart.animate, ...change };
    if (next.duration === undefined) delete next.duration;
    if (!next.play) delete next.play;
    patch({ animate: Object.keys(next).length ? next : undefined });
  };
  // a kind that needs properties of one type gets the first of them when the ones the chart has are not
  const changeKind = (next: ChartKind) => {
    const change: { [K in keyof ChartDef]?: ChartDef[K] | undefined } = { kind: next };
    if (isPoints(next)) {
      const x = numbers.find((prop) => prop.id === chart.x) ?? numbers[0];
      const y = numbers.find((prop) => prop.id === chart.y.property && prop !== x) ?? numbers.find((prop) => prop !== x);
      const size = numbers.find((prop) => prop.id === chart.size) ?? numbers.find((prop) => prop !== x && prop !== y) ?? y;
      if (x) change.x = x.id;
      if (y) change.y = { ...chart.y, property: y.id };
      change.size = next === 'bubble' ? size?.id : undefined;
    } else if (next === 'calendar' && !(xProp && isDate(xProp))) {
      const date = database.properties.find(isDate);
      if (date) change.x = date.id;
    } else if (next === 'heatmap' && !chart.by) {
      change.by = database.properties.find((prop) => prop.id !== chart.x)?.id;
    }
    patch(change);
  };
  const scheme = chart.scheme ?? '';
  const duration = chart.animate?.duration;
  const props = (list: PropDef[]) => list.map((prop) => <option key={prop.id} value={prop.id}>{prop.name}</option>);
  return <Popover anchor={anchor} onClose={onClose} label={t('database.chartSettings')} className="db-panel">
    <ViewField label={t('database.chartKind')} value={kind} change={(next) => changeKind(next as ChartKind)}>
      {Object.entries(KINDS).map(([name, label]) => <option key={name} value={name}>{t(label)}</option>)}
    </ViewField>
    {isPoints(kind) ? <>
      <ViewField label={t('database.chartXAxis')} value={chart.x} change={(x) => patch({ x })}>{props(numbers)}</ViewField>
      <ViewField label={t('database.chartYAxis')} value={chart.y.property ?? ''} change={(id) => patch({ y: { ...chart.y, property: id || undefined } })}>
        <option value="">{t('database.none')}</option>{props(numbers)}
      </ViewField>
      {kind === 'bubble' && <ViewField label={t('database.chartSize')} value={chart.size ?? ''} change={(size) => patch({ size: size || undefined })}>
        <option value="">{t('database.none')}</option>{props(numbers)}
      </ViewField>}
    </> : <>
      <ViewField label={t('database.chartX')} value={chart.x} change={(x) => patch({ x })}>
        <option value={TITLE_PROP}>{t('database.name')}</option>{props(database.properties)}
      </ViewField>
      {xProp && isDate(xProp) && kind !== 'calendar' && <ViewField label={t('database.chartDates')} value={chart.xGroup ?? 'month'} change={(group) => patch({ xGroup: group as ChartDef['xGroup'] })}>
        {GROUPS.map((group) => <option key={group} value={group}>{t(ZOOM_LABELS[group])}</option>)}
      </ViewField>}
      {SPLITS.includes(kind) && <ViewField label={t('database.chartBy')} value={chart.by ?? ''} change={(by) => patch({ by: by || undefined })}>
        <option value="">{t('database.none')}</option>{props(database.properties.filter((prop) => prop.id !== chart.x))}
      </ViewField>}
      <ViewField label={t('database.chartY')} value={chart.y.property ?? ''} change={(id) => {
        const found = database.properties.find((prop) => prop.id === id);
        const functions = found ? chartFunctions(found) : [];
        const fn = chart.y.property && functions.includes(chart.y.function) ? chart.y.function
          : functions.includes('sum') ? 'sum' : functions[0] ?? 'countAll';
        patch({ y: found ? { property: id, function: fn } : { function: 'countAll' } });
      }}><option value="">{t('database.chartCountRows')}</option>{props(database.properties)}</ViewField>
      {property && <ViewField label={t('database.chartCalculation')} value={chart.y.function} change={(fn) => patch({ y: { ...chart.y, function: fn as AggregateFunction } })}>
        {chartFunctions(property).map((fn) => <option key={fn} value={fn}>{aggregateLabel(fn)}</option>)}
      </ViewField>}
      <ViewField label={t('database.chartSort')} value={chart.sort ?? 'x'} change={(sort) => patch({ sort: sort as ChartDef['sort'] })}>
        <option value="x">{t('database.chartSortX')}</option><option value="value">{t('database.chartSortValue')}</option>
      </ViewField>
      <ViewSwitch label={t('database.chartHideEmpty')} on={!!chart.hideEmpty} toggle={() => patch({ hideEmpty: !chart.hideEmpty })} />
      {STACKS.includes(kind) && <ViewSwitch label={t('database.chartStacked')} on={!!chart.stacked} toggle={() => patch({ stacked: chart.stacked ? undefined : true })} />}
    </>}
    <ViewField label={t('database.chartScheme')} value={scheme} change={(next) => patch({ scheme: (next || undefined) as ChartDef['scheme'] })}>
      <option value="">{t('database.none')}</option>{SCHEMES.map((name) => <option key={name} value={name}>{colorLabel(name)}</option>)}
    </ViewField>
    {kind !== 'cloud' && <>
      <ViewSwitch label={t('database.chartAnimation')} on={duration !== 0} toggle={() => animate({ duration: duration === 0 ? undefined : 0 })} />
      <ViewSwitch label={t('database.chartPlay')} on={!!chart.animate?.play} toggle={() => animate({ play: !chart.animate?.play })} />
    </>}
  </Popover>;
}

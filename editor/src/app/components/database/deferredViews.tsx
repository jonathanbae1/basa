// Load only when a database first selects this layout, not on every text page.
import { t } from '../../i18n';
import { lazyOverlay } from '../lazyOverlay';
import type { ViewProps } from './TableView';
import type { PanelProps } from './ViewPanels';

const pending = () => <p className="muted db-hint" role="status">{t('database.loadingView')}</p>;
function unavailable(error: unknown) {
  console.error('Cannot load database layout', error);
  return { default: () => <p className="db-chart-error" role="alert">{t('database.unavailableView')}</p> };
}
export const ChartView = lazyOverlay<ViewProps & { today: string }>(
  () => import('./ChartView').then(m => ({ default: m.ChartView }), unavailable), pending,
);
export const TimelineView = lazyOverlay<ViewProps>(
  () => import('./TimelineView').then(m => ({ default: m.TimelineView }), unavailable), pending,
);
// the chart's settings carry the lists of every kind, so they load with the first chart that is configured
export const ChartPanel = lazyOverlay<PanelProps>(() => import('./ChartPanel').then(m => ({ default: m.ChartPanel })));

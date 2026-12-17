// The tag cloud: the words of a chart's points, as large as their value, in plain DOM. Its colours are CSS, so it follows
// the page's appearance without being drawn again.
import { PALETTE, type ChartSpec, type ChartSpecPoint } from './spec';

const SMALLEST = 13;
const LARGEST = 36;
// how much of its colour the least and the most valuable word keep when the chart has a scheme
const FAINTEST = 40;

export interface CloudOptions {
  // a word with a link or rows is a button that calls this; a word without is text
  onOpen?: (point: ChartSpecPoint) => void;
}

export function drawCloud(target: HTMLElement, spec: ChartSpec, { onOpen }: CloudOptions): () => void {
  const points = spec.series[0]?.points ?? [];
  const values = points.map(point => point.value ?? 0);
  const low = Math.min(...values);
  const high = Math.max(...values);
  // the share of the way from the smallest value to the largest; the middle when they are all alike
  const share = (value: number) => (high > low ? (value - low) / (high - low) : 0.5);
  const list = document.createElement('ul');
  list.className = 'chart-cloud';
  points.forEach((point, index) => {
    const ratio = share(point.value ?? 0);
    const colour = spec.scheme
      ? `color-mix(in srgb, var(--c-${spec.scheme}-text) ${Math.round(FAINTEST + (100 - FAINTEST) * ratio)}%, var(--surface-page))`
      : `var(--c-${point.color ?? PALETTE[index % PALETTE.length]}-text)`;
    const open = onOpen && (point.link || point.rows?.length);
    const word = document.createElement(open ? 'button' : 'span');
    word.className = 'chart-word';
    word.textContent = point.label;
    word.style.fontSize = `${Math.round(SMALLEST + (LARGEST - SMALLEST) * ratio)}px`;
    word.style.color = colour;
    word.title = point.text ?? `${point.value ?? ''}${spec.unit ?? ''}`;
    if (open) {
      (word as HTMLButtonElement).type = 'button';
      word.setAttribute('aria-label', `${point.label}: ${word.title}`);
      word.addEventListener('click', () => onOpen(point));
    }
    const item = document.createElement('li');
    item.append(word);
    list.append(item);
  });
  target.replaceChildren(list);
  return () => list.remove();
}

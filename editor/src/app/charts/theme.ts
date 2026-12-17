// The colours a chart draws with, read from the page's custom properties so a chart follows the light and dark
// appearance, the accent and an app-wide colour theme, and the way the editor learns that one of them changed.
import type { ChartScheme } from '../../core/model';
import { SCHEMES } from './schemes';
import { PALETTE } from './spec';

// how much of the colour a step of a scheme keeps; the rest is the page background
const STEPS = [20, 40, 60, 80, 100] as const;

export interface ChartTheme {
  text: string;
  muted: string;
  border: string;
  background: string;
  // the page's font stack; empty when the page names none
  font: string;
  // `--c-<name>-text` of every name of PALETTE
  colors: Record<string, string>;
  palette: string[];
  // five steps per scheme, from the faintest (20 %) to the colour itself
  ramps: Record<ChartScheme, string[]>;
}

type Rgba = [number, number, number, number];

function parse(color: string): Rgba | null {
  const hex = /^#([0-9a-f]{3,4}|[0-9a-f]{6}|[0-9a-f]{8})$/i.exec(color)?.[1];
  if (hex) {
    const full = hex.length <= 4 ? [...hex].map(digit => digit + digit).join('') : hex;
    const [r, g, b, a] = [0, 2, 4, 6].map(at => full.slice(at, at + 2)).map(pair => (pair ? parseInt(pair, 16) : 255));
    return [r!, g!, b!, a! / 255];
  }
  const inside = /^rgba?\(([^)]*)\)$/i.exec(color)?.[1];
  if (!inside) return null;
  const parts = inside.split(/[\s,/]+/).filter(Boolean);
  if (parts.length < 3) return null;
  const channels = parts.slice(0, 3).map(Number);
  const alpha = parts[3] === undefined ? 1 : parts[3].endsWith('%') ? Number(parts[3].slice(0, -1)) / 100 : Number(parts[3]);
  const all = [...channels, alpha];
  return all.some(Number.isNaN) ? null : [channels[0]!, channels[1]!, channels[2]!, alpha];
}

// zrender reads only the comma form of `rgb()`, and the tokens are written in the space form, so every colour handed to
// ECharts is written again; a colour that is neither hex nor rgb stays as it is
function write(rgba: Rgba): string {
  const [r, g, b, a] = rgba;
  return a >= 1 ? `rgb(${r}, ${g}, ${b})` : `rgba(${r}, ${g}, ${b}, ${Number(a.toFixed(3))})`;
}

export function normalize(color: string): string {
  const rgba = parse(color);
  return rgba ? write([Math.round(rgba[0]), Math.round(rgba[1]), Math.round(rgba[2]), rgba[3]]) : color;
}

// `percent` of `color` over `background`
export function mix(color: string, background: string, percent: number): string {
  const top = parse(color);
  const bottom = parse(background);
  if (!top || !bottom) return `color-mix(in srgb, ${color} ${percent}%, ${background})`;
  const share = percent / 100;
  const channel = (at: 0 | 1 | 2) => Math.round(bottom[at] * (1 - share) + top[at] * share);
  return write([channel(0), channel(1), channel(2), 1]);
}

export function readTheme(root: Element = document.documentElement): ChartTheme {
  const style = getComputedStyle(root);
  const read = (name: string) => normalize(style.getPropertyValue(name).trim());
  const background = read('--surface-page');
  const colors = Object.fromEntries([...PALETTE, ...SCHEMES].map(name => [name, read(`--c-${name}-text`)]));
  return {
    text: read('--text'),
    muted: read('--text-2'),
    border: read('--line'),
    background,
    font: style.getPropertyValue('--font-sans').trim(),
    colors,
    palette: PALETTE.map(name => colors[name]!),
    ramps: Object.fromEntries(SCHEMES.map(name => [name, STEPS.map(step => mix(colors[name]!, background, step))])) as Record<ChartScheme, string[]>,
  };
}

// every attribute the shell writes to the document element for the appearance, the accent and the colour theme's tokens
// (which it sets as inline custom properties)
const WATCHED = ['data-theme', 'data-color-theme', 'data-accent', 'data-colorful', 'class', 'style'];
const listeners = new Set<() => void>();
let observer: MutationObserver | undefined;

// `listener` runs when the page's appearance changes; the returned function stops it
export function onThemeChange(listener: () => void): () => void {
  if (!observer) {
    observer = new MutationObserver(() => listeners.forEach(notify => notify()));
    observer.observe(document.documentElement, { attributes: true, attributeFilter: WATCHED });
  }
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      observer?.disconnect();
      observer = undefined;
    }
  };
}

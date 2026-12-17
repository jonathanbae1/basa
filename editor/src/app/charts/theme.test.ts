// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { SCHEMES } from './schemes';
import { mix, normalize, onThemeChange, readTheme } from './theme';

const root = document.documentElement;
const light: Record<string, string> = {
  '--text': '#1d1d1f', '--text-2': '#5b5b5f', '--line': '#ececeb', '--surface-page': '#fff',
  '--c-green-text': 'rgb(58 110 71)', '--c-blue-text': 'rgb(59 98 140)', '--c-purple-text': 'rgb(103 70 140)',
  '--c-orange-text': 'rgb(163 82 28)', '--c-red-text': 'rgb(163 48 42)',
  '--c-pink-text': 'rgb(154 58 108)', '--c-brown-text': 'rgb(122 82 50)', '--c-yellow-text': 'rgb(135 98 20)', '--c-gray-text': 'rgb(94 90 82)',
};
const apply = (tokens: Record<string, string>) => Object.entries(tokens).forEach(([name, value]) => root.style.setProperty(name, value));

afterEach(() => root.removeAttribute('style'));

describe('readTheme', () => {
  it('reads the text, border and background tokens in the form ECharts parses', () => {
    apply(light);
    const theme = readTheme();
    expect([theme.text, theme.muted, theme.border, theme.background]).toEqual(['rgb(29, 29, 31)', 'rgb(91, 91, 95)', 'rgb(236, 236, 235)', 'rgb(255, 255, 255)']);
    expect(theme.colors.green).toBe('rgb(58, 110, 71)');
    expect(theme.palette).toHaveLength(9);
    expect(theme.palette[0]).toBe(theme.colors.blue);
  });

  it('builds five distinct steps for each scheme, from the background to the colour', () => {
    apply(light);
    const { ramps } = readTheme();
    for (const scheme of SCHEMES) {
      expect(ramps[scheme]).toHaveLength(5);
      expect(new Set(ramps[scheme]).size).toBe(5);
    }
    // the last step is the colour itself and the first keeps 20 % of it over the white page
    expect(ramps.green[4]).toBe('rgb(58, 110, 71)');
    expect(ramps.green[0]).toBe('rgb(216, 226, 218)');
  });

  it('follows the page when its tokens change', () => {
    apply(light);
    const before = readTheme();
    apply({ '--surface-page': '#191919', '--c-green-text': 'rgb(150 200 160)' });
    const after = readTheme();
    expect(after.background).toBe('rgb(25, 25, 25)');
    expect(after.ramps.green[0]).not.toBe(before.ramps.green[0]);
    expect(after.ramps.green[4]).toBe('rgb(150, 200, 160)');
  });
});

describe('mix', () => {
  it('keeps a share of the colour over the background', () => {
    expect(mix('#000', '#fff', 50)).toBe('rgb(128, 128, 128)');
    expect(mix('rgb(0 0 0)', 'rgb(255, 255, 255)', 100)).toBe('rgb(0, 0, 0)');
  });

  it('leaves a colour it cannot read to the browser', () => {
    expect(mix('oklch(60% 0.1 150)', '#fff', 40)).toBe('color-mix(in srgb, oklch(60% 0.1 150) 40%, #fff)');
    expect(normalize('oklch(60% 0.1 150)')).toBe('oklch(60% 0.1 150)');
  });

  it('writes a colour with alpha as rgba', () => {
    expect(normalize('#11223380')).toBe('rgba(17, 34, 51, 0.502)');
    expect(normalize('rgb(1 2 3 / 50%)')).toBe('rgba(1, 2, 3, 0.5)');
  });
});

describe('onThemeChange', () => {
  it('runs when the page changes its appearance, until it is stopped', async () => {
    const listener = vi.fn();
    const stop = onThemeChange(listener);
    root.dataset.theme = 'dark';
    await vi.waitFor(() => expect(listener).toHaveBeenCalledTimes(1));
    stop();
    root.dataset.theme = 'light';
    await new Promise(resolve => setTimeout(resolve, 20));
    expect(listener).toHaveBeenCalledTimes(1);
    delete root.dataset.theme;
  });

  it('runs when a colour theme writes its tokens', async () => {
    const listener = vi.fn();
    const stop = onThemeChange(listener);
    root.style.setProperty('--surface-page', '#000');
    await vi.waitFor(() => expect(listener).toHaveBeenCalled());
    stop();
  });
});

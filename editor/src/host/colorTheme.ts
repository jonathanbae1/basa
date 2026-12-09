// Applies an app-wide colour theme (docs/themes.md) to the document: every token of the theme becomes a custom property on the
// root element, which beats the rules of tokens.css for `data-theme` and `data-accent` without touching them. A theme that is
// replaced or removed takes all of its properties away, so nothing of the old one stays.
import type { ColorTheme } from './preferences';

// the properties set by the theme applied last, per root
const applied = new WeakMap<HTMLElement, string[]>();

export function applyColorTheme(root: HTMLElement, theme: ColorTheme | null | undefined): void {
  for (const property of applied.get(root) ?? []) root.style.removeProperty(property);
  applied.delete(root);
  if (!theme) {
    delete root.dataset.colorTheme;
    return;
  }
  const properties: string[] = [];
  for (const [token, value] of Object.entries(theme.tokens)) {
    const property = `--${token}`;
    root.style.setProperty(property, value);
    properties.push(property);
  }
  applied.set(root, properties);
  root.dataset.colorTheme = theme.id;
}

// The document emoji that Notion puts on every page it exports without an icon. A page that carries it was never given
// an icon by its author, so it is drawn like a page without one (the line icon of its kind). This is a display rule only:
// the file keeps the character. The shell has the same rule in apple/Shell/PageRowViews.swift (`PageIcon.own`).
const IMPORTED_DEFAULT_ICON = '📄';

// the icon a page chose for itself, or null when it has none and a fallback is to be drawn; every place that draws the
// fallback of a page asks this one function
export function ownIcon(icon: string | null | undefined): string | null {
  if (!icon) return null;
  const text = icon.replaceAll('\uFE0F', '').trim();
  return text === '' || text === IMPORTED_DEFAULT_ICON ? null : icon;
}

const SVG_NS = 'http://www.w3.org/2000/svg';

// the line icon of a page without an icon, as a DOM element for the node views that are not React components: the
// FileText drawing of lucide (ISC) that PageIcon renders in lists, at the size of the text around it
export function fallbackPageIcon(): SVGSVGElement {
  const svg = document.createElementNS(SVG_NS, 'svg');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('fill', 'none');
  svg.setAttribute('stroke', 'currentColor');
  svg.setAttribute('stroke-width', '1.75');
  svg.setAttribute('stroke-linecap', 'round');
  svg.setAttribute('stroke-linejoin', 'round');
  for (const d of [
    'M6 22a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h8a2.4 2.4 0 0 1 1.704.706l3.588 3.588A2.4 2.4 0 0 1 20 8v12a2 2 0 0 1-2 2z',
    'M14 2v5a1 1 0 0 0 1 1h5', 'M10 9H8', 'M16 13H8', 'M16 17H8',
  ]) {
    const path = document.createElementNS(SVG_NS, 'path');
    path.setAttribute('d', d);
    svg.append(path);
  }
  return svg;
}

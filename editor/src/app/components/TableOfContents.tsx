// The page's outline, the way Notion draws it: a column of short dashes at the right edge of the view, one per
// heading, the section being read dark. The pointer on the dashes opens a panel with the headings written out,
// and a heading in it scrolls the page to that heading.
import type { Editor } from '@tiptap/core';
import type { Node as ProseNode } from '@tiptap/pm/model';
import { useCallback, useEffect, useRef, useState } from 'react';
import type { PageWidth } from '../../host/preferences';
import { t } from '../i18n';

export interface TocHeading {
  pos: number;
  level: 1 | 2 | 3;
  text: string;
}

// what the dashes need to the right of the text column: the rail's 18px, the 24px it keeps from the edge and a
// 16px gap to the text
const RAIL_ROOM = 60;
const TEXT_WIDTH: Record<PageWidth, number> = { comfortable: 720, wide: 1080, full: Number.POSITIVE_INFINITY };
// the section being read is the last one that has started above this share of the view's height
const READING_LINE = 0.3;
// the heading stops this far under the top of the view when the outline takes you to it
const SCROLL_OFFSET = 24;
const UPDATE_DELAY_MS = 150;
const CLOSE_DELAY_MS = 200;

// H1 to H3 of the document, in order. A toggle heading keeps its level on the toggle's title, and a heading
// with no text has nothing to list
export function collectHeadings(doc: ProseNode): TocHeading[] {
  const found: TocHeading[] = [];
  doc.descendants((node, pos) => {
    const type = node.type.name;
    if (type === 'heading' || type === 'detailsSummary') {
      const level = node.attrs.level as number | null;
      const text = node.textContent.trim();
      if (level !== null && level >= 1 && level <= 3 && text) found.push({ pos, level: level as 1 | 2 | 3, text });
      return false;
    }
    return !node.isTextblock;
  });
  return found;
}

// the index of the heading being read: the last one whose top is at or above the line. Before the first
// heading the first one stands for the page's start. -1 when there are no headings
export function currentSection(tops: readonly number[], line: number): number {
  if (tops.length === 0) return -1;
  let current = 0;
  tops.forEach((top, index) => {
    if (top <= line) current = index;
  });
  return current;
}

// the outline is drawn when there is something to navigate and the dashes do not reach the text. The column is
// centred, so the room on its right is half of what the view has over the text, and that half has to hold the
// rail. `viewWidth` is the width of the scrolling view, which in a split is only its side of the window
export function tocVisible(headings: number, viewWidth: number, width: PageWidth): boolean {
  if (headings < 2) return false;
  return (viewWidth - TEXT_WIDTH[width]) / 2 >= RAIL_ROOM;
}

function sameHeadings(a: readonly TocHeading[], b: readonly TocHeading[]): boolean {
  return a.length === b.length && a.every((h, i) => h.pos === b[i]?.pos && h.level === b[i]?.level && h.text === b[i]?.text);
}

function useHeadings(editor: Editor | null): TocHeading[] {
  const [headings, setHeadings] = useState<TocHeading[]>([]);
  useEffect(() => {
    if (!editor || editor.isDestroyed) {
      setHeadings([]);
      return;
    }
    const refresh = () => {
      if (editor.isDestroyed) return;
      const next = collectHeadings(editor.state.doc);
      setHeadings((last) => (sameHeadings(last, next) ? last : next));
    };
    refresh();
    let timer: ReturnType<typeof setTimeout> | undefined;
    // transactions rather than `update`: the page session loads the host's text with emitUpdate off, and the
    // outline has to follow that too
    const onTransaction = ({ transaction }: { transaction: { docChanged: boolean } }) => {
      if (!transaction.docChanged) return;
      clearTimeout(timer);
      timer = setTimeout(refresh, UPDATE_DELAY_MS);
    };
    editor.on('transaction', onTransaction);
    return () => {
      clearTimeout(timer);
      editor.off('transaction', onTransaction);
    };
  }, [editor]);
  return headings;
}

function headingElement(editor: Editor, pos: number): HTMLElement | null {
  if (editor.isDestroyed) return null;
  const dom = editor.view.nodeDOM(pos);
  return dom instanceof HTMLElement ? dom : null;
}

export function TableOfContents({ editor, width }: { editor: Editor | null; width: PageWidth }) {
  const headings = useHeadings(editor);
  const live = editor && !editor.isDestroyed ? editor : null;
  const scroller = live ? live.view.dom.closest<HTMLElement>('.page-scroll') : null;
  const [viewWidth, setViewWidth] = useState(0);
  const [current, setCurrent] = useState(0);
  const [hovered, setHovered] = useState(false);
  const [focused, setFocused] = useState(false);
  const closeTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const railRef = useRef<HTMLButtonElement>(null);
  const headingsRef = useRef(headings);
  useEffect(() => {
    headingsRef.current = headings;
  });

  useEffect(() => {
    if (!scroller) return;
    const measure = () => setViewWidth(scroller.clientWidth);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroller);
    return () => observer.disconnect();
  }, [scroller]);

  const visible = tocVisible(headings.length, viewWidth, width);

  // follows the reading position: passive, and once per frame however many scroll events arrive
  const locate = useCallback(() => {
    if (!live || !scroller) return;
    const box = scroller.getBoundingClientRect();
    const line = box.top + box.height * READING_LINE;
    const tops = headingsRef.current.map((heading) => {
      const element = headingElement(live, heading.pos);
      if (!element) return Number.POSITIVE_INFINITY;
      const rect = element.getBoundingClientRect();
      // a heading inside a closed toggle has no box, so it never counts as the one being read
      return rect.width === 0 && rect.height === 0 ? Number.POSITIVE_INFINITY : rect.top;
    });
    setCurrent(currentSection(tops, line));
  }, [live, scroller]);

  useEffect(() => {
    if (!scroller || !visible) return;
    let frame = 0;
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        locate();
      });
    };
    locate();
    scroller.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule);
    return () => {
      if (frame) cancelAnimationFrame(frame);
      scroller.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
    };
  }, [scroller, visible, locate, headings]);

  useEffect(() => () => clearTimeout(closeTimer.current), []);

  useEffect(() => {
    const rail = railRef.current;
    const dash = rail?.children[Math.min(current, headings.length - 1)] as HTMLElement | undefined;
    if (!rail || !dash) return;
    if (dash.offsetTop < rail.scrollTop) {
      rail.scrollTop = dash.offsetTop;
    } else if (dash.offsetTop + dash.offsetHeight > rail.scrollTop + rail.clientHeight) {
      rail.scrollTop = dash.offsetTop + dash.offsetHeight - rail.clientHeight;
    }
  }, [current, headings, visible]);
  if (!live || !scroller || !visible) return null;

  const open = hovered || focused;
  const label = t('slash.items.toc.title');
  const active = Math.min(current, headings.length - 1);

  const enter = () => {
    clearTimeout(closeTimer.current);
    setHovered(true);
  };
  const leave = () => {
    clearTimeout(closeTimer.current);
    closeTimer.current = setTimeout(() => setHovered(false), CLOSE_DELAY_MS);
  };

  const go = (index: number) => {
    const heading = headingsRef.current[index];
    if (!heading) return;
    const element = headingElement(live, heading.pos);
    if (!element) return;
    setCurrent(index);
    // the caret goes to the heading's start so typing carries on from there. The view takes focus without
    // scrolling, the scroll below is the only movement
    live.commands.setTextSelection(heading.pos + 1);
    if (live.isEditable) live.view.focus();
    const box = scroller.getBoundingClientRect();
    const reduced = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
    scroller.scrollTo({
      top: Math.max(0, scroller.scrollTop + element.getBoundingClientRect().top - box.top - SCROLL_OFFSET),
      behavior: reduced ? 'auto' : 'smooth',
    });
  };

  return (
    <div
      className="toc"
      onPointerEnter={enter}
      onPointerLeave={leave}
      onFocus={() => setFocused(true)}
      onBlur={(event) => {
        if (!event.currentTarget.contains(event.relatedTarget)) setFocused(false);
      }}
      onKeyDown={(event) => {
        if (event.key !== 'Escape' || !open) return;
        event.stopPropagation();
        clearTimeout(closeTimer.current);
        setHovered(false);
        setFocused(false);
        if (event.target instanceof HTMLElement) event.target.blur();
      }}
    >
      {open && (
        <nav className="toc-panel" role="navigation" aria-label={label}>
          <ul>
            {headings.map((heading, index) => (
              <li key={`${heading.pos}`} style={{ paddingLeft: (heading.level - 1) * 16 }}>
                <button
                  type="button"
                  className={`toc-item${index === active ? ' is-current' : ''}`}
                  aria-current={index === active ? 'location' : undefined}
                  // the button must not take focus on a press: the view takes it on the click, or nothing does
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => go(index)}
                >
                  <span className="toc-label">{heading.text}</span>
                </button>
              </li>
            ))}
          </ul>
        </nav>
      )}
      <button
        type="button"
        ref={railRef}
        className={`toc-rail${headings.length > 24 ? ' is-dense' : ''}`}
        aria-label={label}
        aria-expanded={open}
        // a press on the dashes only has to show the panel, the pointer already did that
        onMouseDown={(event) => event.preventDefault()}
      >
        {headings.map((heading, index) => (
          <span
            key={`${heading.pos}`}
            className={`toc-dash level-${heading.level}${index === active ? ' is-current' : ''}`}
            aria-hidden="true"
          />
        ))}
      </button>
    </div>
  );
}

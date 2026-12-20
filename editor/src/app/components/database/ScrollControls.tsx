import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { t } from '../../i18n';

// A table or a board scrolls sideways inside a frame; the frame carries the edge shading. A view with lanes has one
// scroller, and one frame, per lane.
export const SCROLLER = '.db-scroll-frame > :is(.db-table-wrap, .db-board)';
// a press of an arrow moves the view by this share of the scroller's width
const PAGE = 0.8;
// the arrow keys, with the scroller itself focused, move it by this many pixels
const KEY_STEP = 64;
// a wheel that counts lines moves this many pixels a line
const LINE = 16;
// content this close to an edge does not count as hidden past it
const SLACK = 1;

interface Reach { overflow: boolean; start: boolean; end: boolean }
const NONE: Reach = { overflow: false, start: false, end: false };

const scrollersOf = (host: HTMLElement): HTMLElement[] => [...host.querySelectorAll<HTMLElement>(SCROLLER)];
const overflows = (scroller: HTMLElement) => scroller.scrollWidth - scroller.clientWidth > SLACK;
const reducedMotion = () => typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;

/**
 * The row above a table or a board: arrows and a hint while a scroller of the view overflows sideways, and the
 * `children` (the hidden groups of a board) at its end, which show whether anything overflows or not. The row takes no
 * space while it shows nothing. It also drives what every scroller of its parent needs: the edge shading, the keys of a
 * focused scroller, and, for lanes, one shared horizontal position.
 */
export function ScrollRow({ children }: { children?: ReactNode }) {
  const row = useRef<HTMLDivElement>(null);
  const [reach, setReach] = useState<Reach>(NONE);
  const measure = useRef<() => void>(() => {});
  const observe = useRef<(scrollers: HTMLElement[]) => void>(() => {});
  const go = useRef<(direction: -1 | 1) => void>(() => {});

  useLayoutEffect(() => {
    const host = row.current!.parentElement!;
    // the scroll events this row caused itself on the other lanes, by the position it set
    const echoes = new Map<HTMLElement, number>();
    const update = () => {
      const next: Reach = { overflow: false, start: false, end: false };
      for (const scroller of scrollersOf(host)) {
        const over = overflows(scroller);
        const start = over && scroller.scrollLeft > SLACK;
        const end = over && scroller.scrollLeft < scroller.scrollWidth - scroller.clientWidth - SLACK;
        next.overflow ||= over;
        next.start ||= start;
        next.end ||= end;
        const frame = scroller.parentElement!;
        frame.toggleAttribute('data-shade-start', start);
        frame.toggleAttribute('data-shade-end', end);
        // a classic scrollbar lies over the bottom of the frame: the shades stop above it
        frame.style.setProperty('--db-scrollbar', `${scroller.offsetHeight - scroller.clientHeight}px`);
      }
      setReach((old) => (old.overflow === next.overflow && old.start === next.start && old.end === next.end ? old : next));
    };
    measure.current = update;

    const watched = new Set<Element>();
    const resizes = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update);
    observe.current = (scrollers) => {
      if (!resizes) return;
      const next = new Set<Element>(scrollers.flatMap((scroller) => [scroller, ...scroller.children]));
      for (const element of watched) if (!next.has(element)) { resizes.unobserve(element); watched.delete(element); }
      for (const element of next) if (!watched.has(element)) { resizes.observe(element); watched.add(element); }
    };

    const onScroll = (event: Event) => {
      const source = event.target;
      if (!(source instanceof HTMLElement) || !source.matches(SCROLLER)) return;
      if (echoes.get(source) === source.scrollLeft) echoes.delete(source);
      else {
        echoes.delete(source);
        for (const other of scrollersOf(host)) {
          if (other === source || other.scrollLeft === source.scrollLeft) continue;
          const before = other.scrollLeft;
          other.scrollLeft = source.scrollLeft;
          // a position the lane cannot take starts no scroll event, so there is no echo to wait for
          if (other.scrollLeft !== before) echoes.set(other, other.scrollLeft);
        }
      }
      update();
    };
    // Shift with the vertical wheel moves a scroller sideways. A wheel that reports a sideways delta (a trackpad, a
    // platform that swaps the axes itself) is left to the engine, and so is a plain vertical wheel, which scrolls the page.
    const onWheel = (event: WheelEvent) => {
      if (!event.shiftKey || event.deltaX !== 0 || event.deltaY === 0 || event.ctrlKey || event.altKey || event.metaKey) return;
      const scroller = event.target instanceof Element ? event.target.closest<HTMLElement>(SCROLLER) : null;
      if (!scroller || !overflows(scroller)) return;
      const before = scroller.scrollLeft;
      scroller.scrollLeft += event.deltaMode === 1 ? event.deltaY * LINE : event.deltaMode === 2 ? event.deltaY * scroller.clientWidth : event.deltaY;
      // at an edge the wheel goes on to the page
      if (scroller.scrollLeft !== before) event.preventDefault();
    };
    // Home, End and the arrows act on the scroller itself, never on a cell, a card or a grip inside it
    const onKeyDown = (event: KeyboardEvent) => {
      const scroller = event.target;
      if (!(scroller instanceof HTMLElement) || !scroller.matches(SCROLLER) || event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
      const max = scroller.scrollWidth - scroller.clientWidth;
      if (event.key === 'ArrowLeft') scroller.scrollLeft -= KEY_STEP;
      else if (event.key === 'ArrowRight') scroller.scrollLeft += KEY_STEP;
      else if (event.key === 'Home') scroller.scrollLeft = 0;
      else if (event.key === 'End') scroller.scrollLeft = max;
      else return;
      event.preventDefault();
    };
    go.current = (direction) => {
      const scrollers = scrollersOf(host);
      const lead = scrollers.find(overflows);
      if (!lead) return;
      // the other lanes follow the one that moves (onScroll)
      const max = lead.scrollWidth - lead.clientWidth;
      lead.scrollTo({ left: Math.min(max, Math.max(0, lead.scrollLeft + direction * PAGE * lead.clientWidth)), behavior: reducedMotion() ? 'auto' : 'smooth' });
    };
    host.addEventListener('scroll', onScroll, true);
    host.addEventListener('keydown', onKeyDown);
    host.addEventListener('wheel', onWheel, { passive: false });
    return () => {
      host.removeEventListener('scroll', onScroll, true);
      host.removeEventListener('keydown', onKeyDown);
      host.removeEventListener('wheel', onWheel);
      resizes?.disconnect();
      measure.current = () => {};
      observe.current = () => {};
    };
  }, []);

  // whatever the parent drew again (columns shown or collapsed, rows added) may have changed what overflows
  useLayoutEffect(() => {
    const scrollers = scrollersOf(row.current!.parentElement!);
    observe.current(scrollers);
    measure.current();
  });

  return <div className="db-scroll-row" ref={row}>
    <div className="db-scroll-hint" hidden={!reach.overflow}>
      <button className="icon-button tiny" type="button" aria-label={t('database.scrollLeft')} disabled={!reach.start} onClick={() => go.current(-1)}><ChevronLeft size={13} /></button>
      <span>{t('database.scrollAcross')}</span>
      <button className="icon-button tiny" type="button" aria-label={t('database.scrollRight')} disabled={!reach.end} onClick={() => go.current(1)}><ChevronRight size={13} /></button>
    </div>
    {children}
  </div>;
}

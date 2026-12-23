import { createElement, Suspense } from 'react';
import type { ComponentType, ReactNode } from 'react';

// Base UI is a large part of the editor and nothing on screen at start-up needs it: a menu, a list or a picker is opened by
// a person. So each overlay is a wrapper that loads the real component, in a chunk of its own, the first time it is shown.
// Nothing is drawn until the chunk is there (a few milliseconds from the app's own files), unless the wrapper says what to
// draw meanwhile. Once loaded it renders at once, as if it were imported; the boundary stays around it, as an overlay that
// was open while its chunk loaded would else be replaced, and lose its focus, the next time it renders.
const registry: Array<() => Promise<void>> = [];

export function lazyOverlay<P extends object>(
  load: () => Promise<{ default: ComponentType<P> }>,
  fallback?: (props: P) => ReactNode,
): ComponentType<P> {
  let loaded: ComponentType<P> | null = null;
  let pending: Promise<void> | null = null;
  const start = () => (pending ??= load().then((module) => { loaded = module.default; }));
  registry.push(start);

  // inside the boundary: it suspends until the chunk is there, and draws the component when React tries it again
  function Loading(props: P) {
    if (!loaded) throw start();
    return createElement(loaded, props);
  }
  return function Overlay(props: P) {
    return createElement(Suspense, { fallback: fallback?.(props) ?? null }, createElement(Loading, props));
  };
}

// every overlay loaded now, so that a test finds them drawn in the same turn as it opens them
export const preloadOverlays = (): Promise<unknown> => Promise.all(registry.map((start) => start()));

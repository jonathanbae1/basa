// The editor only addresses its own pane; the native host manages tabs and page selection.
export type PaneId = 'main' | 'side';

export function usePane(): PaneId {
  return 'main';
}

export function targetPane(): PaneId {
  return 'main';
}

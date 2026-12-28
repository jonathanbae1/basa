declare global {
  interface Window {
    basaResourceBases?: { readonly files: string; readonly embed: string };
  }
}

const defaults = { files: 'basa://files/', embed: 'basa://embed/' } as const;

// Read at every use so a document-start shim can install the pair before the editor's modules run.
export function resourceBase(kind: 'files' | 'embed'): string {
  const bases = typeof window === 'undefined' ? undefined : window.basaResourceBases;
  return bases?.[kind] ?? defaults[kind];
}

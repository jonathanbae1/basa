/// <reference types="vitest/config" />
import { defineConfig } from 'vite';
import type { Plugin } from 'vite';
import react from '@vitejs/plugin-react';

// `virtual:basa-emoji` exports EMOJI_FILES, the names of the bundled emoji images. The set is empty because no
// images are shipped, so Emoji.tsx draws the system emoji. To ship images, list their names here and emit the files.
function emojiImages(): Plugin {
  const virtual = 'virtual:basa-emoji';
  return {
    name: 'basa-emoji-images',
    resolveId: (id) => (id === virtual ? `\0${virtual}` : null),
    load: (id) => (id === `\0${virtual}` ? 'export const EMOJI_FILES = new Set();' : null),
  };
}

// `virtual:basa-code-languages` exports CODE_LANGUAGES, the names of the grammars in lowlight's `common` set. The language
// picker lists them without loading the grammars, which are a separate chunk (codeHighlight.ts).
function codeLanguages(): Plugin {
  const virtual = 'virtual:basa-code-languages';
  return {
    name: 'basa-code-languages',
    resolveId: (id) => (id === virtual ? `\0${virtual}` : null),
    async load(id) {
      if (id !== `\0${virtual}`) return null;
      const { common } = await import('lowlight');
      return `export const CODE_LANGUAGES = ${JSON.stringify(Object.keys(common).sort())};`;
    },
  };
}

// KaTeX's stylesheet lists each font as woff2, woff and ttf. Every web view Basa runs in loads woff2, so the other two
// files are left out of the bundle (about 700 KB on disk) by dropping their `src` entries.
function katexWoff2Only(): Plugin {
  return {
    name: 'basa-katex-woff2-only',
    enforce: 'pre',
    transform: (code, id) => (/katex\.min\.css(?:\?|$)/.test(id)
      ? code.replace(/,url\([^)]*\.(?:woff|ttf)\) format\("(?:woff|truetype)"\)/g, '')
      : null),
  };
}

export default defineConfig({
  plugins: [react(), emojiImages(), codeLanguages(), katexWoff2Only()],
  // relative, so the build loads from basa://editor/ or any static path
  base: './',
  build: {
    target: 'es2022',
    sourcemap: false,
    // one local bundle loaded from disk, a large chunk costs nothing
    chunkSizeWarningLimit: 4000,
  },
  test: {
    include: ['src/**/*.test.{ts,tsx}'],
    exclude: ['**/*.browser.test.{ts,tsx}'],
    environment: 'node',
    setupFiles: ['./src/test-setup.ts'],
  },
});

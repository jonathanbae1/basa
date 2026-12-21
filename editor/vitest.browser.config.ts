/// <reference types="vitest/config" />
import { defineConfig } from 'vitest/config';
import { playwright } from '@vitest/browser-playwright';
import react from '@vitejs/plugin-react';
import type { Plugin } from 'vite';

// Browser-mode tests: real Chromium and WebKit layout, so CSS that happy-dom cannot evaluate (positioning,
// overflow, wrapping) is exercised. Run with `npm run test:browser`. Plugins mirror vite.config.ts so the
// virtual:basa-emoji / virtual:basa-code-languages modules resolve in the browser too.
function emojiImages(): Plugin {
  const virtual = 'virtual:basa-emoji';
  return {
    name: 'basa-emoji-images',
    resolveId: (id) => (id === virtual ? `\0${virtual}` : null),
    load: (id) => (id === `\0${virtual}` ? 'export const EMOJI_FILES = new Set();' : null),
  };
}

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
  base: './',
  test: {
    include: ['src/**/*.browser.test.{ts,tsx}'],
    browser: {
      enabled: true,
      provider: playwright(),
      headless: true,
      instances: [
        { browser: 'chromium', headless: true },
        { browser: 'webkit', headless: true },
      ],
    },
  },
});

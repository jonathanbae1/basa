import '@fontsource-variable/inter/index.css';
import '@fontsource-variable/jetbrains-mono/index.css';
import './app/styles/fonts.css';
import './app/styles/tokens.css';
import './app/styles/frame.css';
import './app/styles/blocks.css';
import './app/styles/marks.css';
import './app/styles/overlays.css';
import './app/styles/database.css';
import './app/styles/touch.css';
import './app/styles/print.css';
import { createRoot } from 'react-dom/client';
import { initCore } from './core/loader';
import { moveOlderKeys } from './host/storageKeys';

// The editor's core is a WebAssembly module. Modules that call it, or read its
// constants while they load (host/mirror.ts, the editor and the database views), are imported only after
// initCore resolved, so none of them runs before the module is there. A static import would run first.
async function main(): Promise<void> {
  await initCore(`${import.meta.env.BASE_URL}basa_wasm.wasm`);
  // Keep the runtime language registry behind its own chunk. A static import
  // here makes the Korean table a first-paint dependency on English launches.
  const { initLocale, dateLocale } = await import('./app/i18n');
  await initLocale();
  const systemLocale = dateLocale();
  let language = systemLocale;
  document.documentElement.lang = language;
  moveOlderKeys();
  const [{ createTransport, EditorBridge }, { KeystrokeMeter }, { effectiveAppearance }, { applyColorTheme }, { App }] = await Promise.all([
    import('./bridge/bridge'),
    import('./bridge/metrics'),
    import('./host/preferences'),
    import('./host/colorTheme'),
    import('./shell/App'),
  ]);

  const meter = new KeystrokeMeter(document);
  const bridge = new EditorBridge(createTransport(), meter);
  // Portals and suggestion menus live outside the editor root. Let block handlers run first.
  document.addEventListener('contextmenu', (event) => event.preventDefault());
  const view = createRoot(document.getElementById('root')!);
  const render = () => view.render(<App bridge={bridge} />);

  function applyPreferences(): void {
    const prefs = bridge.host.getPreferences();
    const root = document.documentElement;
    const next = prefs.localeSystem === false && prefs.locale ? prefs.locale : systemLocale;
    if (next !== language) {
      language = next;
      void initLocale([next]).then(() => {
        if (language !== next) return;
        root.lang = dateLocale();
        // Reconcile the same tree: never discard the live TipTap session or selection.
        render();
      }).catch(error => {
        if (language === next) language = dateLocale();
        console.error('Could not load the editor language', error);
      });
    }
    root.dataset.theme = effectiveAppearance(prefs);
    root.toggleAttribute('data-reduced-motion', prefs.reduceMotion === true);
    applyColorTheme(root, prefs.colorTheme);
    root.dataset.accent = prefs.accent;
    root.dataset.colorful = prefs.colorful ? 'true' : 'false';
    root.spellcheck = prefs.spellcheck;
  }
  applyPreferences();
  bridge.host.subscribePreferences(applyPreferences);
  // theme 'system' is resolved by applyPreferences each time, so an appearance change only needs to run it again
  matchMedia('(prefers-color-scheme: dark)').addEventListener('change', applyPreferences);

  window.basa = { receive: (message) => bridge.receive(message) };

  render();
}

// Navigation can finish while the WASM and editor chunks are still loading.
window.basaStartup = main().catch((error: unknown) => {
  // no bridge exists yet to report through, so the failure is shown where the editor would be
  console.error('the editor did not start', error);
  document.getElementById('root')!.textContent = `The editor did not start: ${error instanceof Error ? error.message : String(error)}`;
}).finally(() => window.dispatchEvent(new Event('basa-started')));

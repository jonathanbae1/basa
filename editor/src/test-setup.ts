// Tests mount the editor without a shell: the WebAssembly core is loaded from the file `npm run build:wasm`
// (scripts/build-wasm.mjs) puts in public/, and an EditorHost whose transport drops every message is set.
// The modules that call the core are imported after the load (they read its constants when they load).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { initCore } from './core/loader';

const wasm = path.resolve(import.meta.dirname, '..', 'public', 'basa_wasm.wasm');
let bytes: Buffer;
try {
  bytes = readFileSync(wasm);
} catch (error) {
  throw new Error(`the WebAssembly core is missing at ${wasm}: run "npm run build:wasm" first (${(error as Error).message})`);
}
await initCore(bytes);

const { BridgeHost } = await import('./host/bridgeHost');
const { setHost } = await import('./host/EditorHost');
const { hostContext } = await import('./host/hostContext');
const { Dispatch } = await import('./bridge/dispatch');

const transport = { post: () => {}, request: () => Promise.reject(new Error('No host')) };
setHost(new BridgeHost(hostContext(transport, new Dispatch(() => {})), () => null));

// the overlays that load on first use are loaded now, so that a test finds one drawn in the turn that opens it
const { preloadOverlays } = await import('./app/components/lazyOverlay');
await import('./app/components/Menu');
await import('./app/components/Select');
await import('./app/components/Combobox');
await import('./app/components/EmojiPicker');
await import('./app/components/Popover');
await import('./app/components/DatePopover');
await import('./app/editor/SuggestionMenu');
await preloadOverlays();

// Builds the WebAssembly core and puts it where the editor reads it:
//
//   node scripts/build-wasm.mjs
//
// runs `cargo build -p basa-wasm --target wasm32-unknown-unknown --profile release-wasm` at the
// repository root, shrinks target/wasm32-unknown-unknown/release-wasm/basa_wasm.wasm with `wasm-opt -Oz` (the
// `binaryen` package of this folder) and writes the result to editor/public/basa_wasm.wasm. Vite copies public/ into
// dist/ unchanged, so the bundle carries the module beside index.html and main.tsx loads it from `BASE_URL`.
// `npm run build` calls this before vite. BASA_WASM names a module built already (CI builds it once and hands it to the
// jobs that need it); then cargo is not run and that file is shrunk instead.
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const prebuilt = process.env.BASA_WASM;
const built = prebuilt
  ? path.resolve(prebuilt)
  : path.join(root, 'target', 'wasm32-unknown-unknown', 'release-wasm', 'basa_wasm.wasm');
const asset = path.join(root, 'editor', 'public', 'basa_wasm.wasm');

if (prebuilt) {
  if (!existsSync(built)) {
    console.error(`BASA_WASM names ${built}, which does not exist`);
    process.exit(1);
  }
} else {
  const cargo = spawnSync(
    'cargo',
    ['build', '-p', 'basa-wasm', '--target', 'wasm32-unknown-unknown', '--profile', 'release-wasm'],
    { cwd: root, stdio: 'inherit' },
  );
  if (cargo.error || cargo.status !== 0) {
    console.error(`the WebAssembly build failed (${cargo.error?.message ?? `exit ${cargo.status}`})`);
    process.exit(cargo.status ?? 1);
  }
}

// Only the features the module already uses are enabled, so wasm-opt cannot introduce an instruction the web views
// did not need before (bulk memory for memory.copy, saturating float-to-int for `as` casts).
mkdirSync(path.dirname(asset), { recursive: true });
// binaryen's wasm-opt is a Node script: run by this node, it needs no shell, which node_modules/.bin's launcher does on
// Windows (a .cmd file there, which Node does not spawn without one).
const opt = spawnSync(
  process.execPath,
  [path.join(root, 'editor', 'node_modules', 'binaryen', 'bin', 'wasm-opt'),
    '-Oz', '--enable-bulk-memory', '--enable-bulk-memory-opt', '--enable-nontrapping-float-to-int', built, '-o', asset],
  { stdio: 'inherit' },
);
if (opt.error || opt.status !== 0) {
  console.error(`wasm-opt failed (${opt.error?.message ?? `exit ${opt.status}`}); run "npm ci" in editor/`);
  process.exit(opt.status ?? 1);
}
console.log(`${path.relative(root, asset)}: ${statSync(asset).size} bytes`);

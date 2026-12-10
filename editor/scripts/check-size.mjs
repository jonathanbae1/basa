// Size budgets of the editor bundle. `npm run build` runs this after vite, so a build over budget
// fails; `node scripts/check-size.mjs [dist]` runs it alone on a built bundle.
//
// Measured on dist/:
//   - wasmBytes: basa_wasm.wasm, the Rust core. Its size varies by about a kilobyte between build folders (a path
//     string or two), so the limit sits above the measurement by more than that.
//   - firstPaintBytes: what the page fetches before the first editable frame, apart from the wasm: the entry chunk of
//     index.html, every chunk it imports statically or loads with import() at start-up (main.tsx), and the
//     stylesheet. Mermaid, KaTeX and the code grammars are not in it; lazyChunks names them, and the check fails when
//     one of them is.
//   - totalBytes: every file of dist/.
// size-budget.json holds the limits: the sizes at the time of writing plus about 2 percent, so a change that adds a
// dependency to the first paint or doubles the wasm fails and ordinary edits do not.
import { readFileSync, readdirSync, statSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const editor = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const dist = path.resolve(process.argv[2] ?? path.join(editor, 'dist'));
const budget = JSON.parse(readFileSync(path.join(editor, 'size-budget.json'), 'utf8'));

function files(dir) {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) =>
    entry.isDirectory() ? files(path.join(dir, entry.name)) : [path.join(dir, entry.name)]);
}

const html = readFileSync(path.join(dist, 'index.html'), 'utf8');
const entry = /<script[^>]*src="\.\/([^"]+\.js)"/.exec(html)?.[1];
if (!entry) throw new Error(`${dist}/index.html names no entry script`);
const styles = [...html.matchAll(/<link[^>]*rel="stylesheet"[^>]*href="\.\/([^"]+)"/g)].map((match) => match[1]);

// chunk -> the chunks it imports statically (`from"./x.js"`, `import"./x.js"`) or loads with import(`./x.js`)
// Chunk names are the bundle's own URLs, with `/` on every system: `path.posix`, so that on Windows a chunk reached
// twice (as the entry, and from a chunk that imports it) is one name and counted once.
function imports(chunk) {
  const source = readFileSync(path.join(dist, chunk), 'utf8');
  const dir = path.posix.dirname(chunk);
  const found = [...source.matchAll(/(?:\bfrom\s*|\bimport\s*|\bimport\(\s*)[`"']\.\/([^`"']+\.js)[`"']/g)];
  return found.map((match) => path.posix.join(dir, match[1]));
}

const startup = new Set();
const queue = [entry];
while (queue.length > 0) {
  const chunk = queue.pop();
  if (startup.has(chunk)) continue;
  startup.add(chunk);
  // the entry's import() calls are the modules main.tsx loads before rendering; deeper import() calls are lazy
  const source = readFileSync(path.join(dist, chunk), 'utf8');
  const lazy = new Set([...source.matchAll(/\bimport\(\s*[`"']\.\/([^`"']+\.js)[`"']\s*\)/g)].map((match) => path.posix.join(path.posix.dirname(chunk), match[1])));
  for (const next of imports(chunk)) {
    if (!lazy.has(next) || chunk === entry) queue.push(next);
  }
}

const size = (name) => statSync(path.join(dist, name)).size;
const measured = {
  wasmBytes: size('basa_wasm.wasm'),
  firstPaintBytes: [...startup, ...styles].reduce((sum, name) => sum + size(name), 0),
  totalBytes: files(dist).reduce((sum, file) => sum + statSync(file).size, 0),
};

const failures = [];
for (const [name, value] of Object.entries(measured)) {
  const limit = budget.limits[name];
  const verdict = value <= limit ? 'ok' : 'OVER';
  console.log(`${name.padEnd(16)} ${String(value).padStart(10)} / ${String(limit).padStart(10)}  ${verdict}`);
  if (value > limit) failures.push(`${name} is ${value} bytes, over its limit of ${limit}`);
}
for (const chunk of startup) {
  const hit = budget.lazyChunks.find((prefix) => path.basename(chunk).startsWith(prefix));
  if (hit) failures.push(`${chunk} loads at start-up but ${hit} should load only when a page needs it`);
}
console.log(`start-up chunks: ${[...startup].map((chunk) => path.basename(chunk)).sort().join(', ')}`);
if (failures.length > 0) {
  for (const failure of failures) console.error(`size budget: ${failure}`);
  process.exit(1);
}

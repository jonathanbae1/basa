#!/usr/bin/env node
// Reduces the observable Markdown format behaviour of one Basa build over a corpus to deterministic
// JSON, and compares such reductions (scripts/check/format-freeze.sh calls it; spec/format-freeze.json is its
// recorded output; `diff` compares the reductions of two builds):
//
//   node format-probe.mjs run   --basa <cli> --wasm <basa_wasm.wasm> --core <core.ts> --corpus freeze|full
//                               --out <dir> [--corpus-dir <dir>] [--notion <vault>]
//   node format-probe.mjs freeze --out <dir> --frozen <json> [--record --seconds N]
//   node format-probe.mjs diff   --a <dir> --b <dir> --report <md> [--label-a ..] [--label-b ..] [--seconds N]
//   node format-probe.mjs corpus --corpus freeze|full --corpus-dir <dir> [--notion <vault>]
//   node format-probe.mjs self-test --basa .. --wasm .. --core ..
//
// Output directory: docs/<name>.json (one per input document: kinds doc, md, blocks, tree, writeback,
// fmpatch) and vaults/<name>.json (kinds list_pages, search_pages, list_tags, get_graph, list_rows,
// conflict_copy). Ids the write path adds and every clock-dependent field are normalised; every other
// byte is the build's own. See the comments at `normalize` for the exact list.
//
// Node 22.18 or newer strips the types of core.ts itself.

import { spawn, execFileSync } from 'node:child_process';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO = path.resolve(HERE, '../..');
const SEED = 0x0b5a_f0;
const FIXED_TIME = new Date('2001-01-01T00:00:00Z'); // every vault file carries this mtime: the search recency term is then 0
const SIZES = {
  tiny: { wasm: 8, vault: 8 },
  freeze: { wasm: 1200, vault: 90 },
  full: { wasm: 10000, vault: 1000 },
};
const BATCH = 30; // documents per generated or standalone batch vault: small enough that the vault sessions run in parallel
const DOC_KINDS = ['doc', 'md', 'blocks', 'tree', 'writeback', 'fmpatch'];
const VAULT_KINDS = ['list_pages', 'search_pages', 'list_tags', 'get_graph', 'list_rows', 'conflict_copy'];
const QUERIES = [
  'the', 'plan', 'page', 'note', '"to do"', '-the plan', '#tag', '#project', 'alpha beta', 'café', 'cafe', '한글', 'ㅎㄱ',
  'jobapp', 'database', 'link', 'date', 'x',
];
const PROBE_TAG = 'probe-tag';
const SUFFIX = ' ~p';

// ------------------------------------------------------------------------------------------ helpers

const sha = (data) => crypto.createHash('sha256').update(data).digest('hex');
const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const rel = (p) => p.split(path.sep).join('/');

function walk(dir, filter = () => true) {
  const out = [];
  const visit = (d, prefix) => {
    for (const entry of fs.readdirSync(d, { withFileTypes: true }).sort((x, y) => cmp(x.name, y.name))) {
      const r = prefix ? `${prefix}/${entry.name}` : entry.name;
      if (entry.isDirectory()) visit(path.join(d, entry.name), r);
      else if (entry.isFile() && filter(r)) out.push(r);
    }
  };
  visit(dir, '');
  return out;
}

const isMd = (name) => /\.md$/i.test(name);

function setTimes(dir) {
  const visit = (d) => {
    for (const entry of fs.readdirSync(d, { withFileTypes: true })) {
      const p = path.join(d, entry.name);
      if (entry.isDirectory()) visit(p);
      fs.utimesSync(p, FIXED_TIME, FIXED_TIME);
    }
    fs.utimesSync(d, FIXED_TIME, FIXED_TIME);
  };
  visit(dir);
}

function deepMap(value, fn) {
  if (typeof value === 'string') return fn(value);
  if (Array.isArray(value)) return value.map((v) => deepMap(v, fn));
  if (value && typeof value === 'object') {
    const out = {};
    for (const [k, v] of Object.entries(value)) out[k] = deepMap(v, fn);
    return out;
  }
  return value;
}

function bytesRecord(buf) {
  const record = { len: buf.length, sha256: sha(buf) };
  try {
    record.text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(buf);
  } catch {
    record.base64 = buf.toString('base64');
  }
  return record;
}

function parseArgs(argv) {
  const args = { _: [] };
  for (let i = 0; i < argv.length; i += 1) {
    const a = argv[i];
    if (a.startsWith('--')) {
      const key = a.slice(2);
      if (['record', 'keep-work', 'self-test', 'verbose'].includes(key)) args[key] = true;
      else args[key] = argv[(i += 1)];
    } else args._.push(a);
  }
  return args;
}

function fail(message) {
  process.stderr.write(`format-probe: ${message}\n`);
  process.exit(1);
}

// ----------------------------------------------------------------------------------------- generator
// A seeded generator of the Markdown Basa reads (spec/FORMAT.md, docs/agent-guide.md section 8).

function mulberry32(seed) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) | 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const WORDS = [
  'alpha', 'beta', 'plan', 'review', 'budget', 'garden', 'launch', 'notes', 'meeting', 'report', 'draft', 'ship', 'week', 'idea',
  'travel', 'recipe', 'café', 'naïve', 'über', '한글', '테스트', '계획', '日本語', 'メモ', 'αβγ', 'привет', 'to', 'do', 'the', 'and',
  'a', 'x', 'page', 'link', 'date', 'database', 'tag', 'note', 'project', 'invoice', 'résumé',
];
const SPECIALS = ['*', '_', '~', '#', '|', '<', '>', '&', '[', ']', '\\', '`', '$', '^', '!', '=', '+', '1.', '-', '😀', '&amp;', '\\*'];
const LANGS = ['js', 'ts', 'rust', 'python', 'json', 'bash', 'html', 'sql', ''];
const CALLOUTS = ['note', 'tip', 'warning', 'danger', 'info', 'quote', 'abstract', 'bug'];

function makeG(seed) {
  const r = mulberry32(seed);
  for (let i = 0; i < 4; i += 1) r();
  const g = {
    r,
    int: (a, b) => a + Math.floor(r() * (b - a + 1)),
    chance: (p) => r() < p,
    pick: (arr) => arr[Math.floor(r() * arr.length)],
  };
  g.pad = (n, w) => String(n).padStart(w, '0');
  g.date = () => `${g.int(2024, 2027)}-${g.pad(g.int(1, 12), 2)}-${g.pad(g.int(1, 28), 2)}`;
  g.id4 = () => Array.from({ length: g.int(3, 6) }, () => 'abcdefghijklmnopqrstuvwxyz0123456789'[g.int(0, 35)]).join('');
  return g;
}

function words(g, min = 1, max = 5) {
  const n = g.int(min, max);
  const out = [];
  for (let i = 0; i < n; i += 1) out.push(g.chance(0.04) ? g.pick(SPECIALS) : g.pick(WORDS));
  return out.join(' ');
}

function linkTarget(g, ctx) {
  const t = g.int(0, 4);
  if (t === 0) return `Page ${g.int(1, 9)}`;
  if (t === 1) return 'Plan';
  return `gen-${g.pad(g.int(0, Math.max(0, ctx.total - 1)), 5)}`;
}

function mark(g, ctx) {
  switch (g.int(0, 21)) {
    case 0: return `**${words(g, 1, 3)}**`;
    case 1: return `*${words(g, 1, 3)}*`;
    case 2: return `~~${words(g, 1, 2)}~~`;
    case 3: return `\`${words(g, 1, 2)}\``;
    case 4: return `[${words(g, 1, 2)}](https://example.com/${g.pick(WORDS)}?q=${g.int(0, 99)})`;
    case 5: return `==${words(g, 1, 3)}==`;
    case 6: return `$${g.pick(['x^2', 'a_1+b_2', '\\frac{a}{b}', 'E=mc^2'])}$`;
    case 7: return `[[${linkTarget(g, ctx)}]]`;
    case 8: return `[[${linkTarget(g, ctx)}#${words(g, 1, 2)}]]`;
    case 9: return `[[${linkTarget(g, ctx)}|${words(g, 1, 2)}]]`;
    case 10: return `![[${g.pick([linkTarget(g, ctx), 'image.png', 'clip.pdf'])}]]`;
    case 11: return `#${g.pick(['tag', 'project', 'q4', 'a/b', 'to_do', 'x-y', '2026'])}`;
    case 12: return `***${words(g, 1, 2)}***`;
    case 13: return `**${words(g, 1, 2)} *${words(g, 1, 2)}* ${words(g, 1, 2)}**`;
    case 14: return `[${words(g, 1, 2)}](${linkTarget(g, ctx)}.md)`;
    case 15: return `![${words(g, 1, 2)}](img/${g.pick(WORDS)}.png "${words(g, 1, 2)}")`;
    case 16: {
      const tag = g.pick(['kbd', 'sub', 'sup', 'mark']);
      return `<${tag}>${words(g, 1, 2)}</${tag}>`;
    }
    case 17: return `[^${g.int(1, 3)}]`;
    case 18: return `==**${words(g, 1, 2)}**==`;
    case 19: return `<https://example.com/${g.int(0, 99)}>`;
    case 20: return `${words(g, 1, 2)}  \n${words(g, 1, 2)}`; // hard break
    default: return `**${words(g, 1, 2)}**`;
  }
}

function inline(g, ctx, parts = g.int(1, 4)) {
  const out = [];
  for (let i = 0; i < parts; i += 1) out.push(g.chance(0.5) ? words(g, 1, 5) : mark(g, ctx));
  return out.join(' ');
}

function maybeId(g, ctx) {
  if (!g.chance(0.12)) return '';
  const id = g.id4();
  if (ctx.ids.has(id) && !g.chance(0.02)) return '';
  ctx.ids.add(id);
  return ` ^${id}`;
}

function markerLine(g, ctx) {
  if (!g.chance(0.1)) return '';
  const id = `m${g.id4()}`;
  if (ctx.ids.has(id)) return '';
  ctx.ids.add(id);
  return `\n^${id}`;
}

function listItems(g, ctx, kind, depth = 0) {
  const n = g.int(1, 4);
  const pad = '  '.repeat(depth);
  const bullet = g.pick(['-', '*', '+']);
  const lines = [];
  for (let i = 0; i < n; i += 1) {
    let head;
    if (kind === 'bullet') head = `${bullet} `;
    else if (kind === 'ordered') head = `${i + 1}${depth ? '.' : g.pick(['.', ')'])} `;
    else {
      const done = g.chance(0.4) ? 'x' : ' ';
      head = `- [${done}] `;
    }
    let text = inline(g, ctx, g.int(1, 2));
    if (kind === 'task' && g.chance(0.5)) text += ` 📅 ${g.date()}`;
    if (kind === 'task' && g.chance(0.1)) text += ` 📅 ${g.date()} 📅 ${g.date()}`;
    lines.push(`${pad}${head}${text}`);
    if (depth < 2 && g.chance(0.25)) lines.push(listItems(g, ctx, g.pick(['bullet', 'ordered', 'task']), depth + 1).replace(/^/gm, '  '));
  }
  if (kind === 'bullet' && g.chance(0.12)) lines.push(`- [ ] ${inline(g, ctx, 1)} 📅 ${g.date()}`); // a mixed list: a group span
  return lines.join('\n');
}

function table(g, ctx) {
  const cols = g.int(2, 4);
  const cell = () => (g.chance(0.12) ? `${words(g, 1, 2)} \\| ${words(g, 1, 2)}` : g.chance(0.3) ? mark(g, ctx) : words(g, 1, 3));
  const row = () => `| ${Array.from({ length: cols }, cell).join(' | ')} |`;
  const aligns = Array.from({ length: cols }, () => g.pick(['---', ':---', '---:', ':---:']));
  const lines = [row(), `| ${aligns.join(' | ')} |`];
  const body = g.int(1, 4);
  for (let i = 0; i < body; i += 1) lines.push(row());
  let head = '';
  if (g.chance(0.1)) head += '<!-- header-column -->\n';
  if (g.chance(0.1)) head = `<!-- table-widths: ${Array.from({ length: cols }, () => g.int(1, 300)).join(',')} -->\n${head}`;
  return head + lines.join('\n') + markerLine(g, ctx);
}

function codeFence(g, ctx) {
  const lang = g.pick(LANGS);
  const inner = Array.from({ length: g.int(1, 5) }, () => (g.chance(0.15) ? '```' : g.pick(['let x = 1;', 'fn main() {}', words(g, 2, 6), '  indented', ''])));
  const hasFence = inner.includes('```');
  const fence = hasFence ? '````' : g.pick(['```', '```', '~~~']);
  const info = g.chance(0.05) ? 'html embed' : lang;
  return `${fence}${info}\n${inner.join('\n')}\n${fence}${markerLine(g, ctx)}`;
}

function simpleBlock(g, ctx) {
  switch (g.int(0, 3)) {
    case 0: return `${inline(g, ctx)}`;
    case 1: return listItems(g, ctx, 'bullet');
    case 2: return `${inline(g, ctx)}\n\n${inline(g, ctx)}`;
    default: return `### ${words(g, 1, 3)}`;
  }
}

function callout(g, ctx) {
  const fold = g.pick(['', '', '+', '-']);
  const title = g.chance(0.6) ? ` ${words(g, 1, 3)}` : '';
  const body = [];
  for (let i = 0; i < g.int(0, 3); i += 1) body.push(g.chance(0.25) ? listItems(g, ctx, 'bullet') : inline(g, ctx));
  const lines = [`> [!${g.pick(CALLOUTS)}]${fold}${title}`];
  for (const part of body) for (const line of part.split('\n')) lines.push(`> ${line}`.trimEnd());
  return lines.join('\n') + markerLine(g, ctx);
}

function details(g, ctx) {
  const open = g.chance(0.4) ? ' open' : '';
  const level = g.int(1, 3);
  const heading = g.chance(0.2) ? `<h${level}>${words(g, 1, 3)}</h${level}>` : words(g, 1, 3).replace(/&/g, '&amp;');
  const blocks = Array.from({ length: g.int(1, 3) }, () => simpleBlock(g, ctx));
  return `<details${open}>\n<summary>${heading}</summary>\n\n${blocks.join('\n\n')}\n\n</details>${markerLine(g, ctx)}`;
}

function columns(g, ctx) {
  const n = g.int(2, 3);
  const cols = Array.from({ length: n }, () => {
    const width = g.chance(0.4) ? ` data-width="${g.pick(['1', '2', '1.5', '0.5', 'x', '0'])}"` : '';
    const blocks = Array.from({ length: g.int(1, 2) }, () => simpleBlock(g, ctx));
    return `<div data-column${width}>\n\n${blocks.join('\n\n')}\n\n</div>`;
  });
  return `<div data-columns>\n${cols.join('\n')}\n</div>${markerLine(g, ctx)}`;
}

function block(g, ctx, nesting = 0) {
  const roll = g.int(0, 99);
  if (roll < 12) return `${'#'.repeat(g.int(1, 4))} ${words(g, 1, 5)}${maybeId(g, ctx)}`;
  if (roll < 34) return Array.from({ length: g.int(1, 3) }, () => inline(g, ctx)).join('\n') + maybeId(g, ctx);
  if (roll < 42) return listItems(g, ctx, 'bullet') + markerLine(g, ctx);
  if (roll < 48) return listItems(g, ctx, 'ordered') + markerLine(g, ctx);
  if (roll < 56) return listItems(g, ctx, 'task') + markerLine(g, ctx);
  if (roll < 60) return Array.from({ length: g.int(1, 3) }, () => `> ${inline(g, ctx)}`).join('\n') + markerLine(g, ctx);
  if (roll < 67) return callout(g, ctx);
  if (roll < 74) return table(g, ctx);
  if (roll < 80) return codeFence(g, ctx);
  if (roll < 84) {
    const body = g.pick(['x = \\frac{a}{b}', 'E = mc^2', '\\sum_{i=0}^n i']);
    return g.chance(0.5) ? `$$\n${body}\n$$${markerLine(g, ctx)}` : `$$ ${body} $$`;
  }
  if (roll < 88) return nesting ? simpleBlock(g, ctx) : details(g, ctx);
  if (roll < 91) return nesting ? simpleBlock(g, ctx) : columns(g, ctx);
  if (roll < 93) return '<!-- toc -->';
  if (roll < 95) return g.pick(['---', '***', '___']);
  if (roll < 96) return `<figure${g.chance(0.5) ? ` data-align="${g.pick(['left', 'center', 'right', 'bogus'])}"` : ''}>\n\n![${words(g, 1, 2)}](img/${g.pick(WORDS)}.png)\n\n<figcaption>\n\n${inline(g, ctx, 1)}\n\n</figcaption>\n\n</figure>`;
  if (roll < 97) return g.pick(['<div class="x">raw</div>', '<!-- a comment -->', '<audio src="a.m4a"></audio>', '<br>']);
  if (roll < 98) return `[^${g.int(1, 3)}]: ${inline(g, ctx, 1)}`;
  if (roll < 99) return `[ref${g.int(1, 3)}]: https://example.com/${g.int(0, 9)} "Title"`;
  return `![${words(g, 1, 2)}](img/${g.pick(WORDS)}.png)`;
}

const B62 = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz';
/** A valid, distinct fractional-index key for the nth document, increasing with n. */
function orderKey(n) {
  const digits = (v, w) => Array.from({ length: w }, (_, i) => B62[Math.floor(v / 62 ** (w - 1 - i)) % 62]).join('');
  if (n < 62) return `a${B62[n]}`;
  if (n < 62 + 3844) return `b${digits(n - 62, 2)}`;
  return `c${digits(n - 62 - 3844, 3)}`;
}

function frontmatter(g, ctx, n) {
  const lines = [];
  if (g.chance(0.55)) lines.push(g.chance(0.5) ? `id: "gen${g.pad(n, 5)}"` : `id: gen${g.pad(n, 5)}`);
  if (g.chance(0.5)) {
    const tags = Array.from({ length: g.int(1, 3) }, () => g.pick(['alpha', 'beta/gamma', 'project', 'q4', 'x_y', '2026a']));
    lines.push(g.chance(0.5) ? `tags: [${tags.join(', ')}]` : `tags:\n${tags.map((t) => `  - ${t}`).join('\n')}`);
  }
  if (g.chance(0.15)) lines.push(`order: ${orderKey(n)}`); // unique per document: equal keys tie on the index id, which is random
  if (g.chance(0.15)) lines.push(`title: "${g.pick(['Planning', 'Café notes', 'Q4: review'])} ${n}"`); // unique: equal titles tie on the random index id
  if (g.chance(0.12)) lines.push(`icon: ${g.pick(['📊', '🌱', '"x"'])}`);
  if (g.chance(0.2)) {
    lines.push(`Status: ${g.pick(['Applied', 'Interview', 'Done'])}`);
    if (g.chance(0.5)) lines.push(`Due: ${g.date()}`);
    if (g.chance(0.5)) lines.push(`Done: ${g.pick(['true', 'false'])}`);
    if (g.chance(0.5)) lines.push(`Score: ${g.int(0, 100)}`);
    if (g.chance(0.3)) lines.push(`Notes: "${words(g, 1, 3)}: x"`);
  }
  if (g.chance(0.03)) lines.push('# a comment');
  if (!lines.length) return '';
  return `---\n${lines.join('\n')}\n---\n`;
}

/** The nth generated document: its bytes (a Buffer) and nothing else. Deterministic in (SEED, n, total). */
function generateDoc(n, total) {
  const g = makeG((SEED + Math.imul(n + 1, 0x9e3779b1)) >>> 0);
  const ctx = { total, ids: new Set() };
  const blocks = [];
  const count = g.chance(0.01) ? 0 : g.int(1, 14);
  for (let i = 0; i < count; i += 1) blocks.push(block(g, ctx));
  let text = frontmatter(g, ctx, n) + blocks.join('\n\n');
  if (text && !text.endsWith('\n')) text += '\n';
  const variant = g.int(0, 99);
  if (variant < 8) text = text.replace(/\n/g, '\r\n'); // CRLF
  else if (variant < 12) text = `\uFEFF${text}`; // BOM
  else if (variant < 18) text = text.replace(/\n+$/, ''); // no final newline
  else if (variant < 20) text = `\uFEFF${text.replace(/\n/g, '\r\n')}`; // BOM and CRLF
  return Buffer.from(text, 'utf8');
}

// -------------------------------------------------------------------------------------------- corpus

/**
 * Materialises the corpus under `dir`: `vaults/<name>/...` for every vault (fixture vaults, starters,
 * the demo vault, batch vaults of standalone documents, the optional private vault), `gen/<n>.md` for
 * generated documents that only the in-process wasm reads, and `manifest.json`.
 * Every document is `{ id, file, vault?, rel? }`: `file` is its path under `dir`, `vault` and `rel` say
 * where the vault session finds it.
 */
function materialize(dir, mode, notion) {
  const size = SIZES[mode];
  if (!size) fail(`unknown corpus ${mode}`);
  fs.rmSync(dir, { recursive: true, force: true });
  fs.mkdirSync(path.join(dir, 'vaults'), { recursive: true });
  const manifest = { mode, wasm_docs: size.wasm, vault_docs: size.vault, vaults: [], docs: [] };
  const standalone = []; // { id, buf }

  const addVault = (name, kind, copy) => {
    const vdir = path.join(dir, 'vaults', name);
    fs.mkdirSync(vdir, { recursive: true });
    copy(vdir);
    manifest.vaults.push({ name, kind });
    return vdir;
  };
  const addVaultDocs = (name, vdir, idOf) => {
    for (const r of walk(vdir, isMd)) manifest.docs.push({ id: idOf(r), file: `vaults/${name}/${r}`, vault: name, rel: r });
  };

  const fixtures = path.join(REPO, 'spec/fixtures');
  const tiny = mode === 'tiny';

  // Fixture vaults.
  const vaultsDir = path.join(fixtures, 'vaults');
  for (const name of fs.readdirSync(vaultsDir).sort(cmp)) {
    if (tiny && name !== 'tracker') continue;
    const root = fs.existsSync(path.join(vaultsDir, name, 'input')) ? path.join(vaultsDir, name, 'input') : path.join(vaultsDir, name);
    const bare = root === path.join(vaultsDir, name);
    const vname = `fixture-${name}`;
    const vdir = addVault(vname, 'fixture', (to) =>
      fs.cpSync(root, to, {
        recursive: true,
        filter: (src) => {
          if (!bare) return true;
          const r = rel(path.relative(root, src));
          return !(r === 'README.md' || r.startsWith('expected') || r.startsWith('read-only'));
        },
      }),
    );
    const base = rel(path.relative(REPO, root));
    addVaultDocs(vname, vdir, (r) => `${base}/${r}`);
  }

  // Standalone Markdown under spec/fixtures (everything that is not inside a vault fixture).
  const standaloneFiles = walk(fixtures, (r) => isMd(r) && !r.startsWith('vaults/'));
  for (const r of tiny ? standaloneFiles.slice(0, 8) : standaloneFiles) standalone.push({ id: `spec/fixtures/${r}`, buf: fs.readFileSync(path.join(fixtures, r)) });

  if (!tiny) {
    // Starter templates: each starter is a vault.
    const starters = path.join(REPO, 'resources/Starters');
    for (const name of fs.readdirSync(starters).sort(cmp)) {
      if (!fs.statSync(path.join(starters, name)).isDirectory()) continue;
      const vname = `starter-${name.replace(/[^A-Za-z0-9._-]+/g, '-')}`;
      const vdir = addVault(vname, 'starter', (to) => fs.cpSync(path.join(starters, name), to, { recursive: true }));
      addVaultDocs(vname, vdir, (r) => `resources/Starters/${name}/${r}`);
    }
    // The example vault, as committed (scripts/check/demo-vault.sh checks that scripts/demo_vault.py still writes it).
    const demo = addVault('demo', 'demo', (to) => fs.cpSync(path.join(REPO, 'examples/demo-vault'), to, { recursive: true }));
    addVaultDocs('demo', demo, (r) => `demo/${r}`);
  }

  if (mode === 'full') {
    const tracked = execFileSync('git', ['ls-files', 'docs', 'README.md'], { cwd: REPO, encoding: 'utf8' }).split('\n').filter((f) => f && isMd(f));
    for (const f of tracked.sort(cmp)) if (fs.existsSync(path.join(REPO, f))) standalone.push({ id: f, buf: fs.readFileSync(path.join(REPO, f)) });
  }

  // Batch vaults of standalone documents.
  const batches = (label, items, bareName) => {
    for (let b = 0; b * BATCH < items.length; b += 1) {
      const part = items.slice(b * BATCH, (b + 1) * BATCH);
      const vname = `batch-${label}-${g2(b)}`;
      const vdir = addVault(vname, 'batch', () => {});
      part.forEach((item, i) => {
        const r = bareName(item, b * BATCH + i);
        fs.writeFileSync(path.join(vdir, r), item.buf);
        manifest.docs.push({ id: item.id, file: `vaults/${vname}/${r}`, vault: vname, rel: r });
      });
    }
  };
  const g2 = (n) => String(n).padStart(2, '0');
  const stand = standalone.filter((s) => !s.id.startsWith('docs/') && s.id !== 'README.md');
  const docs = standalone.filter((s) => s.id.startsWith('docs/') || s.id === 'README.md');
  const safe = (s) => s.replace(/[^A-Za-z0-9._ -]+/g, '_');
  batches('fixtures', stand, (item, i) => `b${String(i).padStart(4, '0')}-${safe(path.basename(item.id))}`);
  batches('docs', docs, (item, i) => `b${String(i).padStart(4, '0')}-${safe(path.basename(item.id))}`);

  // Generated documents: the first `vault` of them also live in batch vaults, all of them go through the wasm.
  const generated = [];
  for (let n = 0; n < size.wasm; n += 1) {
    const buf = generateDoc(n, size.wasm);
    const id = `gen/${String(n).padStart(5, '0')}`;
    if (n < size.vault) generated.push({ id, buf });
    else {
      fs.mkdirSync(path.join(dir, 'gen'), { recursive: true });
      const file = `gen/${String(n).padStart(5, '0')}.md`;
      fs.writeFileSync(path.join(dir, file), buf);
      manifest.docs.push({ id, file });
    }
  }
  batches('gen', generated, (item) => `gen-${item.id.slice(4)}.md`);

  if (notion) {
    const vdir = addVault('notion', 'private', (to) => fs.cpSync(notion, to, { recursive: true }));
    // Private ids: a hash, never the path.
    addVaultDocs('notion', vdir, (r) => `notion/${sha(r).slice(0, 16)}`);
  }

  setTimes(path.join(dir, 'vaults'));
  manifest.docs.sort((x, y) => cmp(x.id, y.id));
  const seen = new Set();
  for (const d of manifest.docs) {
    if (seen.has(d.id)) fail(`duplicate input id ${d.id}`);
    seen.add(d.id);
  }
  fs.writeFileSync(path.join(dir, 'manifest.json'), JSON.stringify(manifest));
  return manifest;
}

// ---------------------------------------------------------------------------------------- MCP client

class Mcp {
  constructor(basa, vault, state) {
    this.basa = basa;
    this.vault = vault;
    this.state = state;
    this.next = 1;
    this.pending = new Map();
    this.buffer = '';
    this.stderr = '';
  }

  async start() {
    fs.mkdirSync(this.state, { recursive: true });
    this.child = spawn(this.basa, ['mcp', '--vault', this.vault, '--writer', 'probe'], {
      env: { ...process.env, BASA_STATE_DIR: this.state, TZ: 'UTC' },
      stdio: ['pipe', 'pipe', 'pipe'],
    });
    this.exited = new Promise((resolve) => this.child.on('close', resolve));
    this.child.stdout.setEncoding('utf8');
    this.child.stdout.on('data', (chunk) => {
      this.buffer += chunk;
      let at;
      while ((at = this.buffer.indexOf('\n')) >= 0) {
        const line = this.buffer.slice(0, at);
        this.buffer = this.buffer.slice(at + 1);
        if (!line.trim()) continue;
        let message;
        try {
          message = JSON.parse(line);
        } catch {
          this.dead(new Error(`basa mcp wrote a line that is not JSON: ${line.slice(0, 200)}`));
          return;
        }
        const waiter = message.id !== undefined ? this.pending.get(message.id) : undefined;
        if (waiter) {
          this.pending.delete(message.id);
          waiter.resolve(message);
        }
      }
    });
    this.child.stderr.on('data', (chunk) => {
      this.stderr += chunk;
    });
    this.child.on('error', (e) => this.dead(e));
    this.child.on('close', () => this.dead(new Error(`basa mcp exited: ${this.stderr.slice(-400)}`)));
    const init = await this.request('initialize', { protocolVersion: '2025-11-25', capabilities: {}, clientInfo: { name: 'format-probe', version: '0' } });
    if (init.result?.protocolVersion !== '2025-11-25') throw new Error(`initialize answered ${JSON.stringify(init).slice(0, 300)}`);
    this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', method: 'notifications/initialized', params: {} })}\n`);
  }

  dead(error) {
    for (const waiter of this.pending.values()) waiter.reject(error);
    this.pending.clear();
  }

  request(method, params) {
    const id = this.next++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`no answer to ${method} within 120 s; stderr: ${this.stderr.slice(-400)}`));
      }, 120_000);
      this.pending.set(id, {
        resolve: (m) => (clearTimeout(timer), resolve(m)),
        reject: (e) => (clearTimeout(timer), reject(e)),
      });
      this.child.stdin.write(`${JSON.stringify({ jsonrpc: '2.0', id, method, params })}\n`);
    });
  }

  /** A tool call: `{ error: true, json }` is a tool-reported error, a JSON-RPC error is `{ rpc: error }`. */
  async call(tool, args) {
    const message = await this.request('tools/call', { name: tool, arguments: args });
    if (message.error) return { error: true, json: { rpc: message.error } };
    const result = message.result ?? {};
    let json = result.structuredContent;
    if (json === undefined) {
      const text = result.content?.[0]?.text;
      try {
        json = JSON.parse(text);
      } catch {
        json = { unparsed: text ?? null };
      }
    }
    return { error: result.isError === true, json };
  }

  async close() {
    try {
      this.child.stdin.end();
    } catch {}
    const timer = setTimeout(() => this.child.kill('SIGKILL'), 10_000);
    await this.exited;
    clearTimeout(timer);
  }
}

function runCli(basa, args, state) {
  return new Promise((resolve, reject) => {
    const child = spawn(basa, args, { env: { ...process.env, BASA_STATE_DIR: state, TZ: 'UTC' }, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    let err = '';
    child.stdout.setEncoding('utf8');
    child.stdout.on('data', (c) => (out += c));
    child.stderr.on('data', (c) => (err += c));
    child.on('error', reject);
    child.on('close', (code) => {
      try {
        resolve({ code, json: JSON.parse(out) });
      } catch {
        reject(new Error(`basa ${args.slice(0, 3).join(' ')} did not print JSON (exit ${code}): ${out.slice(0, 200)} ${err.slice(-200)}`));
      }
    });
  });
}

// ----------------------------------------------------------------------------------- normalisation
// What is normalised, and why nothing else is:
//  - ids the index invents for a page without a persisted `id:` are random per state directory: every such id
//    (found by walking list_pages first) becomes `~<path>` in every reply of the session;
//  - the `id:` a write adds, or replaces in a duplicate's copy, becomes `<NEWID>` in the recorded file bytes;
//    a revision equal to the sha256 of the raw result bytes becomes the sha256 of the normalised bytes;
//  - the timestamp of a conflict copy name (`2026-11-12 093015`) becomes `<ts>`;
//  - `created` and `edited` property values of list_rows are the clock and the file times: `<time>`.
// Every vault file has a fixed mtime so the search recency term is the same 0 on every run.

function normNewId(orig, result) {
  const o = orig.toString('latin1');
  const r = result.toString('latin1');
  const fm = /^(?:\xef\xbb\xbf)?---\r?\n([\s\S]*?)\r?\n---/d.exec(r);
  if (!fm) return result;
  const line = /^(id:[ \t]*)(["']?)([A-Za-z0-9_-]+)\2[ \t]*$/m.exec(fm[1]);
  if (!line || o.includes(line[3])) return result;
  const start = fm.indices[1][0] + line.index + line[1].length + line[2].length;
  return Buffer.from(r.slice(0, start) + '<NEWID>' + r.slice(start + line[3].length), 'latin1');
}

/**
 * Keys the agent doors added after the freeze was recorded: to `list_pages` entries and `search_pages` results
 * (`modified_at`, `best_block`) and to each property of `list_rows`' schema, which `describe_database` shares (`id`,
 * `option_details`, `formula`, `result`; in a relation's settings `partner`, `partner_id`; `date_format`,
 * `description`). The freeze digests the fields it recorded; additions are checked by their own tests
 * (`crates/app/tests/search_filters.rs`, `database_describe.rs`, `schema_tools.rs`). Every other key, a removed key
 * included, still changes the digest.
 * An entry is a list of top-level keys, or `[key, nested keys]` for keys inside an object-valued field.
 */
const ADDED_KEYS = {
  pages: ['modified_at'],
  results: ['modified_at', 'best_block'],
  properties: ['id', 'option_details', 'formula', 'result', 'date_format', 'description', ['relation', ['partner', 'partner_id']]],
};

function dropKeys(entry, keys) {
  const top = new Set(keys.filter((k) => typeof k === 'string'));
  const out = Object.fromEntries(Object.entries(entry).filter(([k]) => !top.has(k)));
  for (const [field, nested] of keys.filter((k) => Array.isArray(k))) {
    if (out[field] && typeof out[field] === 'object' && !Array.isArray(out[field])) out[field] = dropKeys(out[field], nested);
  }
  return out;
}

function frozenFields(reply, listKey) {
  if (!reply || !Array.isArray(reply[listKey])) return reply;
  return { ...reply, [listKey]: reply[listKey].map((e) => dropKeys(e, ADDED_KEYS[listKey])) };
}

/**
 * A `created` property shows the file's birth time. The probe pins every file's modification time to FIXED_TIME, which
 * on macOS also moves the birth time there; Linux keeps the real birth time and has no call to set it. So: the value
 * must be the file's real birth time in the property's display pattern (Basa runs with TZ=UTC), and is then given as
 * FIXED_TIME in that pattern, which is what the recorded digests hold. Any other value becomes a marker naming both
 * values, so it fails the comparison. Only the tokens the corpus uses are known; another token is an error.
 */
const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec'];
function formatUtc(ms, pattern) {
  const t = new Date(ms);
  // FORMAT: created and edited properties without dateFormat use YYYY-MM-DD HH:mm.
  if (pattern == null) return t.toISOString().slice(0, 16).replace('T', ' ');
  const two = (n) => String(n).padStart(2, '0');
  return pattern.replace(/YYYY|MMM|HH|mm|D|d|[A-Za-z]+/g, (token) => {
    switch (token) {
      case 'YYYY': return String(t.getUTCFullYear());
      case 'MMM': return MONTHS[t.getUTCMonth()];
      case 'HH': return two(t.getUTCHours());
      case 'mm': return two(t.getUTCMinutes());
      case 'D': case 'd': return String(t.getUTCDate());
      default: throw new Error(`format probe: date token ${token} in ${pattern} is not known`);
    }
  });
}
function pinBirthTime(reply, created, file) {
  if (!created?.length || !reply?.properties) return reply;
  const birth = Math.floor(fs.statSync(file).birthtimeMs);
  const properties = { ...reply.properties };
  for (const { name, pattern } of created) {
    if (properties[name] == null) continue;
    const expected = formatUtc(birth, pattern);
    // Any other value, the pinned modification time's display included, must not match the recorded digest.
    properties[name] = properties[name] === expected
      ? formatUtc(FIXED_TIME.getTime(), pattern)
      : `<${name} ${JSON.stringify(properties[name])} is not the birth time ${JSON.stringify(expected)}>`;
  }
  return { ...reply, properties };
}

function makeNorm(idMap) {
  return (value, shaMap = new Map()) =>
    deepMap(value, (s) => {
      if (idMap.has(s)) return idMap.get(s);
      if (shaMap.has(s)) return shaMap.get(s);
      return s.replace(/\d{4}-\d{2}-\d{2} \d{6}/g, '<ts>');
    });
}

/**
 * The tree of `basa page read --format tree`: the `id` of a `pageLink` is the target page's index id, or, for a
 * target that resolves to no page, an id invented per state directory. The first become `~path` like everywhere,
 * the others `<unresolved:N>` in order of first appearance in the tree (equal ids stay equal).
 */
function normTree(tree, norm) {
  const unresolved = new Map();
  const known = norm(tree);
  const visit = (node, original) => {
    if (Array.isArray(node)) return node.map((n, i) => visit(n, original?.[i]));
    if (node && typeof node === 'object') {
      const out = {};
      for (const [k, v] of Object.entries(node)) out[k] = visit(v, original?.[k]);
      if (node.type === 'pageLink' && node.attrs && typeof node.attrs.id === 'string' && original?.attrs?.id === node.attrs.id) {
        if (!unresolved.has(node.attrs.id)) unresolved.set(node.attrs.id, `<unresolved:${unresolved.size + 1}>`);
        out.attrs = { ...out.attrs, id: unresolved.get(node.attrs.id) };
      }
      return out;
    }
    return node;
  };
  // `known` has the mapped ids; a pageLink id equal in `known` and `tree` was not mapped.
  return visit(known, tree);
}

// --------------------------------------------------------------------------------------- vault pass

function extractViews(text) {
  const at = text.indexOf('database:');
  if (at < 0) return [];
  const open = text.indexOf('{', at);
  if (open < 0) return [];
  let depth = 0;
  let inString = false;
  for (let i = open; i < text.length; i += 1) {
    const c = text[i];
    if (inString) {
      if (c === '\\') i += 1;
      else if (c === '"') inString = false;
    } else if (c === '"') inString = true;
    else if (c === '{') depth += 1;
    else if (c === '}' && (depth -= 1) === 0) {
      try {
        const views = JSON.parse(text.slice(open, i + 1)).views;
        return Array.isArray(views) ? views.filter((v) => v && typeof v.name === 'string') : [];
      } catch {
        return [];
      }
    }
  }
  return [];
}

/** The text change a replace op sends: the block's own Markdown with a short suffix on one text line. */
function minimalEdit(blockInfo, suffix = SUFFIX) {
  const lines = blockInfo.markdown.split('\n');
  const type = blockInfo.type;
  const textual = ['heading', 'paragraph', 'bulletList', 'orderedList', 'taskList', 'blockquote', 'callout'];
  const withId = (line) => {
    const m = /^(.*?)(\s\^[A-Za-z0-9-]+)$/.exec(line);
    return m ? m[1] + suffix + m[2] : line + suffix;
  };
  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i];
    if (!line.trim()) continue;
    if (textual.includes(type)) {
      if (/^\s*\^[A-Za-z0-9-]+\s*$/.test(line)) continue;
      if (/^\s*([-*_]{3,}|=+)\s*$/.test(line)) continue;
      lines[i] = withId(line);
      return { mode: 'suffix', markdown: lines.join('\n') };
    }
    if (type === 'table' && i >= 2 && /^\s*\|.*\|\s*$/.test(line)) {
      lines[i] = line.replace(/\|\s*$/, `${suffix} |`);
      return { mode: 'suffix', markdown: lines.join('\n') };
    }
    if ((type === 'codeBlock' || type === 'mathBlock') && i >= 1 && i < lines.length - 1 && !/^\s*(```|~~~|\$\$)/.test(line)) {
      lines[i] = line + suffix;
      return { mode: 'suffix', markdown: lines.join('\n') };
    }
  }
  return { mode: 'identity', markdown: blockInfo.markdown };
}

function chooseBlocks(n) {
  return [...new Set([0, Math.floor((n - 1) / 2), n - 1])].filter((i) => i >= 0);
}

async function processVault(vault, ctx) {
  const { corpus, work, basa, docsOf, treeFor } = ctx;
  const vdir = path.join(work, 'vaults', vault.name);
  fs.cpSync(path.join(corpus, 'vaults', vault.name), vdir, { recursive: true, preserveTimestamps: true });
  const mcp = new Mcp(basa, vdir, path.join(work, 'state', vault.name));
  await mcp.start();
  const out = { vault: { kinds: {} }, docs: new Map() };
  try {
    // ---- the page tree and the id map
    const tree = [];
    const raw = [];
    const queue = [{ ref: null, token: null }];
    const idMap = new Map();
    while (queue.length) {
      const { ref, token } = queue.shift();
      for (let offset = 0; ; ) {
        const args = { limit: 1000, offset };
        if (ref) args.parent = ref;
        const r = await mcp.call('list_pages', args);
        tree.push({ parent: token, offset, reply: r.json ? { ...r, json: frozenFields(r.json, 'pages') } : r });
        if (r.error || !Array.isArray(r.json.pages)) break;
        for (const p of r.json.pages) {
          const mine = p.path ?? `${token ?? ''}/${p.title}`;
          if (p.id_persisted === false) idMap.set(p.id, `~${mine}`);
          raw.push(p);
          if (p.subpage_count > 0) queue.push({ ref: p.path ?? p.id, token: mine });
        }
        offset += r.json.pages.length;
        if (!r.json.pages.length || offset >= r.json.total) break;
      }
    }
    const norm = makeNorm(idMap);
    out.vault.kinds.list_pages = norm(tree);

    // ---- vault reads
    const search = [];
    for (const query of QUERIES) search.push({ query, reply: norm(frozenFields((await mcp.call('search_pages', { query, limit: 50 })).json, 'results')) });
    out.vault.kinds.search_pages = search;
    out.vault.kinds.list_tags = norm((await mcp.call('list_tags', {})).json);
    const first = raw.find((p) => p.path)?.path;
    const graphArgs = [{ tags: false, hierarchy: false, orphans: true }, { tags: true, hierarchy: true, orphans: true }, { tags: false, hierarchy: false, orphans: false }];
    if (first) graphArgs.push({ focus: first, depth: 2, tags: true, hierarchy: true });
    const graph = [];
    for (const args of graphArgs) graph.push({ args: norm(args), reply: norm((await mcp.call('get_graph', args)).json) });
    out.vault.kinds.get_graph = graph;

    const rowsOut = [];
    const rowProbe = []; // { path, schema, firstRow }
    const createdProps = new Map(); // database path -> [{ name, pattern }] of its `created` properties
    for (const p of raw.filter((x) => x.kind === 'database' && x.path)) {
      let views = [];
      try {
        views = extractViews(fs.readFileSync(path.join(vdir, p.path), 'utf8'));
      } catch {}
      const variants = [{ view: null }, ...views.map((v) => ({ view: v.name }))];
      const entry = { database: p.path, variants: [] };
      for (const variant of variants) {
        const pages = [];
        let schema = null;
        for (let offset = 0; offset < 1000; ) {
          const args = { database: p.path, limit: 200, offset };
          if (variant.view) args.view = variant.view;
          const r = await mcp.call('list_rows', args);
          schema = r.json?.properties ?? schema;
          const hidden = new Set((schema ?? []).filter((s) => s.type === 'created' || s.type === 'edited').map((s) => s.name));
          createdProps.set(p.path, (schema ?? []).filter((s) => s.type === 'created').map((s) => ({ name: s.name, pattern: s.date_format })));
          const rows = Array.isArray(r.json?.rows)
            ? r.json.rows.map((row) => ({ ...row, values: row.values ? Object.fromEntries(Object.entries(row.values).map(([k, v]) => [k, hidden.has(k) ? '<time>' : v])) : row.values }))
            : null;
          const recorded = frozenFields(r.json, 'properties');
          pages.push(norm(rows ? { ...recorded, rows } : recorded));
          if (!variant.view && offset === 0 && Array.isArray(r.json?.rows) && r.json.rows.length) rowProbe.push({ path: p.path, schema, row: r.json.rows[0] });
          if (!rows || !rows.length) break;
          offset += rows.length;
          if (offset >= r.json.total) break;
        }
        entry.variants.push({ view: variant.view, pages });
      }
      rowsOut.push(entry);
    }
    out.vault.kinds.list_rows = rowsOut;

    // ---- per-document reads
    const docs = docsOf(vault.name);
    const reads = new Map();
    for (const doc of docs) {
      const r = await mcp.call('read_page', { page: doc.rel, format: 'blocks' });
      reads.set(doc.id, r);
      const entry = { blocks: norm(pinBirthTime(r.json, createdProps.get(r.json?.parent?.path), path.join(vdir, doc.rel))) };
      if (treeFor(doc)) {
        const t = await runCli(basa, ['page', 'read', doc.rel, '--format', 'tree', '--vault', vdir], path.join(work, 'state', vault.name));
        entry.tree = normTree(t.json, norm);
      }
      out.docs.set(doc.id, entry);
    }

    // ---- writes: every one on the original bytes of its page
    // A page takes at most one write per round; between rounds every written page gets its original bytes back
    // and the server is given the time to notice (it holds the page's index state: a write that added an `id:`
    // made the id persisted, and the restored file has none; the next write must start from the state of a
    // fresh vault). One wait per round instead of one per write keeps the run within its budget.
    const abs = (r) => path.join(vdir, r);
    const settle = async (touched) => {
      const restored = [];
      for (const t of touched) {
        const tmp = path.join(path.dirname(abs(t.doc.rel)), '.fp-restore');
        fs.writeFileSync(tmp, t.orig); // through a rename, as Basa writes, so a watcher never reads half a file
        fs.utimesSync(tmp, FIXED_TIME, FIXED_TIME);
        fs.renameSync(tmp, abs(t.doc.rel));
        if (t.persisted === false) restored.push(t);
      }
      if (!touched.length) return;
      await new Promise((done) => setTimeout(done, 200)); // the watcher's own delay is about 170 ms
      const deadline = Date.now() + 10_000;
      for (let pending = restored; pending.length; ) {
        await new Promise((done) => setTimeout(done, 25));
        const still = [];
        for (const t of pending) {
          const check = await mcp.call('read_page', { page: t.doc.rel, format: 'markdown' });
          if (!check.error && check.json?.id_persisted !== false) still.push(t);
        }
        pending = still;
        if (pending.length && Date.now() > deadline) throw new Error(`the server did not take ${pending.length} restored page(s) back within 10 s`);
      }
    };
    // A page without a persisted id gets a new index id each time a restore takes its `id:` line away again.
    const aliasOf = (readJson, replyJson, shaMap) => {
      if (readJson?.id_persisted === false && typeof replyJson?.id === 'string' && !idMap.has(replyJson.id)) shaMap.set(replyJson.id, idMap.get(readJson.id) ?? readJson.id);
    };
    const writeProbe = async (doc, orig, tool, args) => {
      const reply = await mcp.call(tool, args);
      const result = fs.readFileSync(abs(doc.rel));
      const normalized = normNewId(orig, result);
      const shaMap = new Map([[sha(result), sha(normalized)]]);
      aliasOf(reads.get(doc.id).json, reply.json, shaMap);
      const conflictFile = reply.json?.conflict?.file;
      if (conflictFile) fs.rmSync(path.join(path.dirname(abs(doc.rel)), conflictFile), { force: true });
      const json = deepMap(reply.json, (s) => s);
      if (json && typeof json === 'object' && 'against' in json) json.against = shaMap.get(json.against) ?? json.against;
      return { error: reply.error, reply: norm(json, shaMap), bytes: bytesRecord(normalized) };
    };
    const candidates = [];
    for (const doc of docs) {
      const entry = out.docs.get(doc.id);
      const read = reads.get(doc.id);
      const revision = read.json?.revision;
      if (read.error || typeof revision !== 'string') {
        entry.writeback = { skipped: 'read failed' };
        entry.fmpatch = { skipped: 'read failed' };
        continue;
      }
      const blocks = Array.isArray(read.json.blocks) ? read.json.blocks : [];
      entry.writeback = blocks.length ? [] : { skipped: read.json.read_only ? `read_only ${read.json.read_only}` : 'no blocks' };
      candidates.push({ doc, entry, orig: fs.readFileSync(abs(doc.rel)), persisted: read.json.id_persisted, revision, blocks });
    }
    for (let r = 0; r < 3; r += 1) {
      const touched = [];
      for (const c of candidates) {
        const index = chooseBlocks(c.blocks.length)[r];
        if (index === undefined) continue;
        const b = c.blocks[index];
        const edit = minimalEdit(b);
        const sent = { op: 'replace', target: b.address, markdown: edit.markdown };
        const rec = await writeProbe(c.doc, c.orig, 'edit_page', { page: c.doc.rel, base_revision: c.revision, ops: [sent] });
        c.entry.writeback.push({ index, type: b.type, mode: edit.mode, sent: norm(sent), ...rec });
        touched.push(c);
      }
      await settle(touched);
    }
    for (const c of candidates) c.entry.fmpatch = {};
    for (const c of candidates) c.entry.fmpatch.tags = await writeProbe(c.doc, c.orig, 'update_page_tags', { page: c.doc.rel, base_revision: c.revision, mode: 'add', tags: [PROBE_TAG] });
    await settle(candidates);

    // ---- update_row: one per database
    const rowTouched = [];
    for (const probe of rowProbe) {
      const c = candidates.find((x) => x.doc.rel === probe.row.path);
      const schema = (probe.schema ?? []).find((s) => !s.computed && ['text', 'number', 'checkbox', 'select', 'multiSelect', 'date', 'url'].includes(s.type));
      if (!c || !schema) continue;
      const current = probe.row.values?.[schema.name];
      const options = schema.options ?? [];
      let value;
      switch (schema.type) {
        case 'text': value = 'probe'; break;
        case 'url': value = 'https://example.invalid/probe'; break;
        case 'number': value = 7; break;
        case 'checkbox': value = !current; break;
        case 'date': value = '2001-02-03'; break;
        case 'select': value = options.find((o) => o !== current) ?? options[0]; break;
        default: value = options.slice(0, 1);
      }
      if (value === undefined) continue;
      const rec = await writeProbe(c.doc, c.orig, 'update_row', { row: c.doc.rel, base_revision: c.revision, properties: { [schema.name]: value } });
      c.entry.fmpatch.update_row = { property: schema.name, value, ...rec };
      rowTouched.push(c);
    }
    await settle(rowTouched);

    // ---- the conflict copy name: one stale edit
    let conflict = { skipped: 'no editable page' };
    for (const c of candidates) {
      const { doc, orig, blocks } = c;
      if (!blocks.length || c.entry.writeback.skipped) continue;
      const target = blocks.findIndex((b) => minimalEdit(b).mode === 'suffix');
      if (target < 0) continue;
      const b = blocks[target];
      const dir = path.dirname(abs(doc.rel));
      const before = new Set(fs.readdirSync(dir));
      const first = await mcp.call('edit_page', { page: doc.rel, base_revision: c.revision, ops: [{ op: 'replace', target: b.address, markdown: minimalEdit(b, ' ~a').markdown }] });
      const stale = await mcp.call('edit_page', { page: doc.rel, base_revision: c.revision, ops: [{ op: 'replace', target: b.address, markdown: minimalEdit(b, ' ~b').markdown }] });
      const page = fs.readFileSync(abs(doc.rel));
      const normalizedPage = normNewId(orig, page);
      const copies = fs.readdirSync(dir).filter((f) => !before.has(f)).sort(cmp);
      const firstMap = new Map([[sha(page), sha(normalizedPage)]]);
      aliasOf(reads.get(doc.id).json, first.json, firstMap);
      const staleMap = new Map();
      aliasOf(reads.get(doc.id).json, stale.json, staleMap);
      if (stale.json?.against) staleMap.set(stale.json.against, sha(normalizedPage));
      conflict = {
        page: doc.rel,
        first: norm(first.json, firstMap),
        stale: norm(stale.json, staleMap),
        page_bytes: bytesRecord(normalizedPage),
        copies: copies.map((f) => ({ name: f.replace(/\d{4}-\d{2}-\d{2} \d{6}/g, '<ts>'), bytes: bytesRecord(normNewId(orig, fs.readFileSync(path.join(dir, f)))) })),
      };
      for (const f of copies) fs.rmSync(path.join(dir, f), { force: true });
      await settle([c]);
      break;
    }
    out.vault.kinds.conflict_copy = conflict;
  } finally {
    await mcp.close();
  }
  return out;
}

// -------------------------------------------------------------------------------------- run command

function docFileName(id) {
  return `${sha(id).slice(0, 10)}-${id.replace(/[^A-Za-z0-9._-]+/g, '_').slice(-60)}.json`;
}

async function pool(items, limit, fn) {
  const results = new Array(items.length);
  let next = 0;
  const workers = Array.from({ length: Math.min(limit, items.length) }, async () => {
    while (next < items.length) {
      const i = next++;
      results[i] = await fn(items[i], i);
    }
  });
  await Promise.all(workers);
  return results;
}

async function run(args) {
  for (const k of ['basa', 'wasm', 'core', 'corpus', 'out']) if (!args[k]) fail(`--${k} is required`);
  const basa = path.resolve(args.basa);
  const mode = args.corpus;
  const outDir = path.resolve(args.out);
  const work = fs.mkdtempSync(path.join(os.tmpdir(), 'basa-fp-'));
  try {
    const t0 = Date.now();
    const lap = (what) => args.verbose && process.stderr.write(`[${((Date.now() - t0) / 1000).toFixed(1)}s] ${what}\n`);
    let corpus = args['corpus-dir'] ? path.resolve(args['corpus-dir']) : path.join(work, 'corpus');
    if (!fs.existsSync(path.join(corpus, 'manifest.json'))) materialize(corpus, mode, args.notion ? path.resolve(args.notion) : null);
    lap('corpus ready');
    const manifest = JSON.parse(fs.readFileSync(path.join(corpus, 'manifest.json'), 'utf8'));
    if (manifest.mode !== mode) fail(`corpus directory holds a ${manifest.mode} corpus, not ${mode}`);

    fs.rmSync(outDir, { recursive: true, force: true });
    fs.mkdirSync(path.join(outDir, 'docs'), { recursive: true });
    fs.mkdirSync(path.join(outDir, 'vaults'), { recursive: true });

    // ---- in-process wasm outputs
    const core = await import(pathToFileURL(path.resolve(args.core)).href);
    await core.initCore(fs.readFileSync(path.resolve(args.wasm)));
    const decoder = new TextDecoder('utf-8', { ignoreBOM: true });
    const privateVault = (d) => d.vault === 'notion';
    const wasmDocs = new Map(); // docs that also go through a vault: held until merged
    for (const d of manifest.docs) {
      const buf = fs.readFileSync(path.join(corpus, d.file));
      const kinds = {};
      try {
        const source = decoder.decode(buf);
        const tree = core.markdownToDoc(source);
        kinds.doc = tree;
        kinds.md = core.docToMarkdown(tree);
      } catch (e) {
        kinds.doc = { error: String(e?.message ?? e) };
        kinds.md = { error: String(e?.message ?? e) };
      }
      const record = { id: d.id, input_sha256: sha(buf), bytes: buf.length, ...(privateVault(d) ? { private: true } : {}), kinds };
      if (d.vault) wasmDocs.set(d.id, record);
      else fs.writeFileSync(path.join(outDir, 'docs', docFileName(d.id)), JSON.stringify(record));
    }

    lap('wasm outputs done');
    // ---- vault sessions
    const docsByVault = new Map();
    for (const d of manifest.docs) if (d.vault) (docsByVault.get(d.vault) ?? docsByVault.set(d.vault, []).get(d.vault)).push(d);
    // tree through `basa page read --format tree` costs one process per page: fixture, starter, demo and tiny
    // inputs and the first documents of each batch vault; never the private vault.
    const treeFor = (d) => {
      const vault = manifest.vaults.find((v) => v.name === d.vault);
      if (vault.kind === 'private') return false;
      if (vault.kind === 'batch') return d.id.startsWith('spec/fixtures/') || (d.id.startsWith('gen/') && Number(d.id.slice(4)) < TREE_GEN[mode]);
      return true;
    };
    const concurrency = Math.max(2, Math.min(16, os.cpus().length));
    // the largest vaults start first, so that the last ones to finish are small
    const order = manifest.vaults.map((v, i) => i).sort((x, y) => (docsByVault.get(manifest.vaults[y].name)?.length ?? 0) - (docsByVault.get(manifest.vaults[x].name)?.length ?? 0) || x - y);
    const ordered = await pool(order, concurrency, async (i) => { const vault = manifest.vaults[i]; const v0 = Date.now(); const r = await processVault(vault, { corpus, work, basa, docsOf: (name) => docsByVault.get(name) ?? [], treeFor }); lap(`vault ${vault.name} ${((Date.now() - v0) / 1000).toFixed(1)}s`); return r; });
    const results = [];
    order.forEach((i, k) => { results[i] = ordered[k]; });

    manifest.vaults.forEach((vault, i) => {
      const r = results[i];
      for (const d of docsByVault.get(vault.name) ?? []) {
        const record = wasmDocs.get(d.id);
        const extra = r.docs.get(d.id) ?? {};
        for (const k of ['blocks', 'tree', 'writeback', 'fmpatch']) if (extra[k] !== undefined) record.kinds[k] = extra[k];
        fs.writeFileSync(path.join(outDir, 'docs', docFileName(d.id)), JSON.stringify(record));
      }
      fs.writeFileSync(
        path.join(outDir, 'vaults', `${vault.name}.json`),
        JSON.stringify({ name: vault.name, vault_kind: vault.kind, ...(vault.kind === 'private' ? { private: true } : {}), kinds: r.vault.kinds }),
      );
    });
    fs.writeFileSync(path.join(outDir, 'meta.json'), JSON.stringify({ corpus: mode, wasm_docs: manifest.wasm_docs, vault_docs: manifest.vault_docs, docs: manifest.docs.length, vaults: manifest.vaults.length }));
  } finally {
    if (!args['keep-work']) fs.rmSync(work, { recursive: true, force: true });
    else process.stderr.write(`work kept at ${work}\n`);
  }
}

const TREE_GEN = { tiny: 8, freeze: 40, full: 200 };

// ------------------------------------------------------------------------------- loading and compare

function loadDigests(dir) {
  const docs = {};
  const vaults = {};
  for (const f of fs.readdirSync(path.join(dir, 'docs')).sort(cmp)) {
    const j = JSON.parse(fs.readFileSync(path.join(dir, 'docs', f), 'utf8'));
    const entry = { input: j.input_sha256 };
    for (const [k, v] of Object.entries(j.kinds)) entry[k] = sha(JSON.stringify(v));
    docs[j.id] = entry;
  }
  for (const f of fs.readdirSync(path.join(dir, 'vaults')).sort(cmp)) {
    const j = JSON.parse(fs.readFileSync(path.join(dir, 'vaults', f), 'utf8'));
    const entry = {};
    for (const [k, v] of Object.entries(j.kinds)) entry[k] = sha(JSON.stringify(v));
    vaults[j.name] = entry;
  }
  const meta = JSON.parse(fs.readFileSync(path.join(dir, 'meta.json'), 'utf8'));
  return { meta, docs, vaults };
}

/** Compares the digests of a run with the frozen record; returns the list of failure lines. */
function freezeCompare(now, frozen) {
  const failures = [];
  const inputChanged = new Set();
  for (const [id, entry] of Object.entries(now.docs)) {
    const old = frozen.docs[id];
    if (!old) {
      failures.push(`new input ${id}`);
      continue;
    }
    if (old.input !== entry.input) {
      failures.push(`input changed ${id}`);
      inputChanged.add(id);
      continue;
    }
    for (const k of new Set([...Object.keys(old), ...Object.keys(entry)])) {
      if (k === 'input') continue;
      if (old[k] !== entry[k]) failures.push(`changed output ${id} kind ${k}`);
    }
  }
  for (const id of Object.keys(frozen.docs)) if (!now.docs[id]) failures.push(`missing input ${id}`);
  const anyInputChange = failures.some((f) => f.startsWith('input changed') || f.startsWith('new input') || f.startsWith('missing input'));
  for (const [name, entry] of Object.entries(now.vaults)) {
    const old = frozen.vaults[name];
    if (!old) {
      failures.push(`new vault ${name}`);
      continue;
    }
    for (const k of new Set([...Object.keys(old), ...Object.keys(entry)])) {
      if (old[k] !== entry[k]) failures.push(`changed vault output ${name} kind ${k}${anyInputChange ? ' (inputs changed too)' : ''}`);
    }
  }
  for (const name of Object.keys(frozen.vaults)) if (!now.vaults[name]) failures.push(`missing vault ${name}`);
  return failures;
}

function freeze(args) {
  if (!args.out || !args.frozen) fail('freeze needs --out and --frozen');
  const now = loadDigests(path.resolve(args.out));
  const record = {
    format: 1,
    corpus: now.meta.corpus,
    generator: { seed: SEED, wasm_docs: now.meta.wasm_docs, vault_docs: now.meta.vault_docs, docs: now.meta.docs, vaults: now.meta.vaults },
    ...(args.seconds ? { recorded_seconds: Number(args.seconds) } : {}),
    docs: now.docs,
    vaults: now.vaults,
  };
  if (args.record) {
    fs.writeFileSync(path.resolve(args.frozen), `${JSON.stringify(record, null, 1)}\n`);
    process.stdout.write(`recorded ${Object.keys(now.docs).length} inputs and ${Object.keys(now.vaults).length} vaults to ${args.frozen}\n`);
    return 0;
  }
  if (!fs.existsSync(args.frozen)) fail(`${args.frozen} does not exist; run with --record`);
  const frozen = JSON.parse(fs.readFileSync(args.frozen, 'utf8'));
  if (frozen.generator?.wasm_docs !== record.generator.wasm_docs || frozen.generator?.vault_docs !== record.generator.vault_docs || frozen.generator?.seed !== SEED) {
    process.stderr.write('format-freeze: the recorded generator settings differ from this run\n');
    return 1;
  }
  const failures = freezeCompare(now, frozen);
  const shown = failures.slice(0, 60);
  for (const f of shown) process.stdout.write(`FAIL ${f}\n`);
  if (failures.length > shown.length) process.stdout.write(`... and ${failures.length - shown.length} more\n`);
  process.stdout.write(failures.length ? `format-freeze: ${failures.length} difference(s) against ${args.frozen}\n` : `format-freeze: ${Object.keys(now.docs).length} inputs and ${Object.keys(now.vaults).length} vaults identical to ${args.frozen}\n`);
  return failures.length ? 1 : 0;
}

function clip(v, n = 160) {
  const s = typeof v === 'string' ? JSON.stringify(v) : JSON.stringify(v) ?? 'undefined';
  return s.length > n ? `${s.slice(0, n)}...(${s.length} chars)` : s;
}

function firstDiff(a, b, at = '') {
  if (typeof a === 'string' && typeof b === 'string') {
    if (a === b) return null;
    let i = 0;
    while (i < a.length && i < b.length && a[i] === b[i]) i += 1;
    return { at, a: `...${a.slice(Math.max(0, i - 30), i + 50)}`, b: `...${b.slice(Math.max(0, i - 30), i + 50)}`, note: `string differs at char ${i} (lengths ${a.length}, ${b.length})` };
  }
  if (Array.isArray(a) && Array.isArray(b)) {
    for (let i = 0; i < Math.min(a.length, b.length); i += 1) {
      const d = firstDiff(a[i], b[i], `${at}[${i}]`);
      if (d) return d;
    }
    return a.length === b.length ? null : { at: `${at}.length`, a: String(a.length), b: String(b.length), note: 'array length differs' };
  }
  if (a && b && typeof a === 'object' && typeof b === 'object' && !Array.isArray(a) && !Array.isArray(b)) {
    const keys = [...Object.keys(a), ...Object.keys(b).filter((k) => !(k in a))];
    for (const k of keys) {
      if (!(k in a)) return { at: `${at}.${k}`, a: '(absent)', b: clip(b[k]), note: 'key only in current' };
      if (!(k in b)) return { at: `${at}.${k}`, a: clip(a[k]), b: '(absent)', note: 'key only in the baseline' };
      const d = firstDiff(a[k], b[k], `${at}.${k}`);
      if (d) return d;
    }
    return null;
  }
  return Object.is(a, b) ? null : { at, a: clip(a), b: clip(b), note: 'value differs' };
}

function readJsonDir(dir, sub) {
  const files = new Map();
  for (const f of fs.readdirSync(path.join(dir, sub)).sort(cmp)) files.set(f, path.join(dir, sub, f));
  return files;
}

/** Compares two output directories; returns { counts, diffs, hashes, totals }. */
function diffOut(aDir, bDir) {
  const counts = {}; // kind -> { compared, differing }
  const diffs = []; // { id, private, kind, first }
  const priv = { docs: 0, vaults: 0, kinds: {}, digests: { a: crypto.createHash('sha256'), b: crypto.createHash('sha256') }, differing: new Set() };
  const bump = (kind, differs) => {
    const c = (counts[kind] ??= { compared: 0, differing: 0 });
    c.compared += 1;
    if (differs) c.differing += 1;
  };
  const only = [];
  for (const sub of ['docs', 'vaults']) {
    const as = readJsonDir(aDir, sub);
    const bs = readJsonDir(bDir, sub);
    for (const f of new Set([...as.keys(), ...bs.keys()])) {
      if (!as.has(f) || !bs.has(f)) {
        only.push(`${sub}/${f} exists only in ${as.has(f) ? 'baseline' : 'current'}`);
        continue;
      }
      const ra = fs.readFileSync(as.get(f), 'utf8');
      const rb = fs.readFileSync(bs.get(f), 'utf8');
      const ja = JSON.parse(ra);
      const jb = JSON.parse(rb);
      const id = sub === 'docs' ? ja.id : `vault ${ja.name}`;
      const isPriv = ja.private === true;
      if (isPriv) priv[sub] += 1;
      if (sub === 'docs' && ja.input_sha256 !== jb.input_sha256) diffs.push({ id, private: isPriv, kind: 'input', first: { at: 'input_sha256', a: ja.input_sha256, b: jb.input_sha256, note: 'the two runs read different inputs' } });
      for (const k of new Set([...Object.keys(ja.kinds), ...Object.keys(jb.kinds)])) {
        const sa = JSON.stringify(ja.kinds[k]);
        const sb = JSON.stringify(jb.kinds[k]);
        const differs = sa !== sb;
        if (isPriv) {
          const c = (priv.kinds[k] ??= { compared: 0, differing: 0 });
          c.compared += 1;
          if (differs) c.differing += 1;
          priv.digests.a.update(`${id}\0${k}\0${sha(sa ?? '')}\n`);
          priv.digests.b.update(`${id}\0${k}\0${sha(sb ?? '')}\n`);
          if (differs) priv.differing.add(`${sub}:${f}`);
          continue;
        }
        bump(k, differs);
        if (differs) diffs.push({ id, private: false, kind: k, first: firstDiff(ja.kinds[k], jb.kinds[k]) ?? { at: '', a: '', b: '', note: 'differs' } });
      }
    }
  }
  return { counts, diffs, only, priv: { docs: priv.docs, vaults: priv.vaults, kinds: priv.kinds, a: priv.digests.a.digest('hex'), b: priv.digests.b.digest('hex'), differingInputs: priv.differing.size } };
}

function diffReport(args) {
  for (const k of ['a', 'b', 'report']) if (!args[k]) fail(`diff needs --${k}`);
  const r = diffOut(path.resolve(args.a), path.resolve(args.b));
  const metaA = JSON.parse(fs.readFileSync(path.join(args.a, 'meta.json'), 'utf8'));
  const total = r.diffs.length + r.only.length + (r.priv.differingInputs || 0);
  const lines = [];
  lines.push('# Differential report: baseline against current build', '');
  lines.push(`Result: **${total === 0 ? 'zero differences' : `${total} difference(s)`}**.`, '');
  lines.push('| | Build |', '|---|---|');
  lines.push(`| baseline | ${args['label-a'] ?? args.a} |`, `| current | ${args['label-b'] ?? args.b} |`);
  lines.push(`| corpus | \`${metaA.corpus}\`: ${metaA.docs} input documents, ${metaA.vaults} vaults; ${metaA.wasm_docs} generated documents through the wasm, ${metaA.vault_docs} of them also through vault sessions |`);
  if (args.seconds) lines.push(`| wall time | ${args.seconds} s for both runs and the comparison |`);
  lines.push('');
  lines.push('## Counts per output kind', '', '| Output kind | Compared | Differing |', '|---|---|---|');
  const kinds = [...DOC_KINDS, ...VAULT_KINDS, 'input'];
  for (const k of kinds) if (r.counts[k]) lines.push(`| ${k} | ${r.counts[k].compared} | ${r.counts[k].differing} |`);
  lines.push('');
  lines.push('A document output kind is compared per input document; a vault output kind per vault. `tree` is compared for the fixture, starter and demo documents and the first documents of each batch vault; `blocks`, `writeback` and `fmpatch` for every document that lives in a vault session.', '');
  lines.push('## Differences', '');
  if (!r.diffs.length && !r.only.length) lines.push('None.', '');
  for (const f of r.only) lines.push(`- ${f}`);
  const shown = r.diffs.slice(0, 200);
  for (const d of shown) {
    lines.push(`### ${d.id} / ${d.kind}`, '', `First difference at \`${d.first.at}\` (${d.first.note}):`, '', '```', `baseline: ${d.first.a}`, `current: ${d.first.b}`, '```', '');
  }
  if (r.diffs.length > shown.length) lines.push(`... and ${r.diffs.length - shown.length} more differing inputs.`, '');
  if (r.priv.docs || r.priv.vaults) {
    lines.push('## Private vault (counts and hashes only)', '');
    lines.push(`${r.priv.docs} documents and ${r.priv.vaults} vault record(s) compared; ${r.priv.differingInputs} differing.`, '');
    lines.push('| Output kind | Compared | Differing |', '|---|---|---|');
    for (const [k, c] of Object.entries(r.priv.kinds).sort((x, y) => cmp(x[0], y[0]))) lines.push(`| ${k} | ${c.compared} | ${c.differing} |`);
    lines.push('', `Digest of all baseline outputs: \`${r.priv.a}\``, '', `Digest of all current outputs: \`${r.priv.b}\``, '');
  }
  fs.writeFileSync(path.resolve(args.report), `${lines.join('\n')}\n`);
  process.stdout.write(`${total === 0 ? 'differential: zero differences' : `differential: ${total} difference(s)`}; report ${args.report}\n`);
  return total === 0 ? 0 : 1;
}

// ------------------------------------------------------------------------------------------ self test

function firstStringLeaf(value, pathParts = []) {
  if (typeof value === 'string' && value.length) return pathParts;
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      const p = firstStringLeaf(value[i], [...pathParts, i]);
      if (p) return p;
    }
  } else if (value && typeof value === 'object') {
    for (const [k, v] of Object.entries(value)) {
      const p = firstStringLeaf(v, [...pathParts, k]);
      if (p) return p;
    }
  }
  return null;
}

function bytesLeaf(value, pathParts = []) {
  if (Array.isArray(value)) {
    for (let i = 0; i < value.length; i += 1) {
      const p = bytesLeaf(value[i], [...pathParts, i]);
      if (p) return p;
    }
  } else if (value && typeof value === 'object') {
    if (value.bytes && typeof value.bytes.text === 'string' && value.bytes.text.length) return [...pathParts, 'bytes', 'text'];
    for (const [k, v] of Object.entries(value)) {
      const p = bytesLeaf(v, [...pathParts, k]);
      if (p) return p;
    }
  }
  return null;
}

function flipByte(root, parts) {
  let node = root;
  for (const p of parts.slice(0, -1)) node = node[p];
  const last = parts[parts.length - 1];
  const s = node[last];
  node[last] = String.fromCharCode(s.charCodeAt(0) ^ 1) + s.slice(1);
}

async function selfTest(args) {
  for (const k of ['basa', 'wasm', 'core']) if (!args[k]) fail(`--${k} is required`);
  const base = fs.mkdtempSync(path.join(os.tmpdir(), 'basa-fp-self-'));
  const problems = [];
  const log = (s) => process.stdout.write(`${s}\n`);
  try {
    const clock = path.join(base, 'clock.md');
    fs.writeFileSync(clock, 'Clock');
    const born = Math.floor(fs.statSync(clock).birthtimeMs);
    const pinned = ms => pinBirthTime(
      { properties: { Created: formatUtc(ms) } }, [{ name: 'Created' }], clock,
    ).properties.Created;
    if (pinned(born) !== '2001-01-01 00:00' || pinned(born + 60000) === '2001-01-01 00:00') {
      problems.push('default-format creation time must match the file before normalization');
    }

    const a = path.join(base, 'a');
    await run({ ...args, corpus: 'tiny', out: a });
    const aDigests = loadDigests(a);
    const frozen = JSON.parse(JSON.stringify({ docs: aDigests.docs, vaults: aDigests.vaults }));
    // The clean copy must pass.
    const clean = path.join(base, 'clean');
    fs.cpSync(a, clean, { recursive: true });
    if (freezeCompare(loadDigests(clean), frozen).length) problems.push('freeze flags an unchanged copy');
    if (diffOut(a, clean).diffs.length) problems.push('diff flags an unchanged copy');
    log('control: an unchanged copy passes both comparisons');

    const docFiles = fs.readdirSync(path.join(a, 'docs'));
    const vaultFiles = fs.readdirSync(path.join(a, 'vaults'));
    const find = (sub, files, kind) => {
      for (const f of files) {
        const j = JSON.parse(fs.readFileSync(path.join(a, sub, f), 'utf8'));
        const v = j.kinds[kind];
        if (v === undefined) continue;
        if (['writeback', 'fmpatch'].includes(kind) ? bytesLeaf(v) : firstStringLeaf(v)) return f;
      }
      return null;
    };
    const targets = [...DOC_KINDS.map((k) => ['docs', docFiles, k]), ...VAULT_KINDS.map((k) => ['vaults', vaultFiles, k])];
    for (const [sub, files, kind] of targets) {
      const f = find(sub, files, kind);
      if (!f) {
        problems.push(`no ${sub} record with a mutable ${kind} output in the self-test corpus`);
        continue;
      }
      const copy = path.join(base, `m-${sub}-${kind}`);
      fs.cpSync(a, copy, { recursive: true });
      const file = path.join(copy, sub, f);
      const j = JSON.parse(fs.readFileSync(file, 'utf8'));
      const parts = ['writeback', 'fmpatch'].includes(kind) ? bytesLeaf(j.kinds[kind]) : firstStringLeaf(j.kinds[kind]);
      flipByte(j.kinds, [kind, ...parts]);
      fs.writeFileSync(file, JSON.stringify(j));
      const id = sub === 'docs' ? j.id : j.name;
      const failures = freezeCompare(loadDigests(copy), frozen);
      const named = failures.filter((x) => x.includes(id) && x.includes(`kind ${kind}`));
      const d = diffOut(a, copy).diffs.filter((x) => x.kind === kind);
      const ok = named.length === 1 && failures.length === 1 && d.length === 1;
      log(`${ok ? 'detected' : 'MISSED  '} ${sub === 'docs' ? 'doc' : 'vault'} output ${kind}: ${named[0] ?? 'no freeze failure naming it'}; diff first difference at ${d[0]?.first.at ?? 'none'}`);
      if (!ok) problems.push(`a flipped byte in ${kind} was not detected exactly once (freeze: ${JSON.stringify(failures)}, diff: ${d.length})`);
    }
    // An input byte flip (the hash of the input itself) is reported as an input change, not as an output change.
    const copy = path.join(base, 'm-input');
    fs.cpSync(a, copy, { recursive: true });
    const f = docFiles[0];
    const j = JSON.parse(fs.readFileSync(path.join(copy, 'docs', f), 'utf8'));
    j.input_sha256 = `${j.input_sha256.slice(0, 63)}${j.input_sha256.endsWith('0') ? '1' : '0'}`;
    fs.writeFileSync(path.join(copy, 'docs', f), JSON.stringify(j));
    const inputFailures = freezeCompare(loadDigests(copy), frozen);
    const okInput = inputFailures.length === 1 && inputFailures[0] === `input changed ${j.id}`;
    log(`${okInput ? 'detected' : 'MISSED  '} input hash change: ${inputFailures[0] ?? 'none'}`);
    if (!okInput) problems.push('an input hash change is not reported as such');
  } finally {
    fs.rmSync(base, { recursive: true, force: true });
  }
  if (problems.length) {
    for (const p of problems) process.stderr.write(`self-test: ${p}\n`);
    return 1;
  }
  log('self-test: every output kind detects a changed byte');
  return 0;
}

// ---------------------------------------------------------------------------------------------- main

const args = parseArgs(process.argv.slice(2));
const command = args._[0] ?? (args['self-test'] ? 'self-test' : 'run');
let code = 0;
try {
  if (command === 'run') await run(args);
  else if (command === 'corpus') {
    materialize(path.resolve(args['corpus-dir']), args.corpus, args.notion ? path.resolve(args.notion) : null);
  } else if (command === 'freeze') code = freeze(args);
  else if (command === 'diff') code = diffReport(args);
  else if (command === 'self-test') code = await selfTest(args);
  else fail(`unknown command ${command}`);
} catch (e) {
  process.stderr.write(`format-probe: ${e?.stack ?? e}\n`);
  code = 1;
}
process.exit(code);

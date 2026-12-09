import { readdir, readFile, writeFile } from 'node:fs/promises';
import { dirname, join, relative, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const editor = dirname(dirname(fileURLToPath(import.meta.url)));
const fixtures = join(editor, '../spec/fixtures');
const corpus = [];

function collect(value, name) {
  if (!value || typeof value !== 'object') return;
  if (value.type === 'doc') {
    corpus.push({ name, doc: value });
    return;
  }
  for (const [key, child] of Object.entries(value)) collect(child, `${name}#${key}`);
}

async function walk(dir) {
  for (const entry of (await readdir(dir, { withFileTypes: true })).sort((a, b) => a.name.localeCompare(b.name, 'en'))) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) await walk(path);
    else if (entry.name === 'expected.json') {
      const name = relative(fixtures, path).split(sep).join('/');
      collect(JSON.parse(await readFile(path, 'utf8')), name);
    }
  }
}

await walk(fixtures);
await writeFile(join(editor, 'src/app/editor/schema-corpus.json'), `${JSON.stringify(corpus, null, 2)}\n`);

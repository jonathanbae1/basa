// Fails when a TypeScript file under `src/` or `vite.config.ts` writes the type `any` (a type annotation, an `as any`, a
// `<any>` assertion or a type argument). `tsconfig.json` has `strict: true`, which only forbids an implicit `any`; this check
// holds the explicit ones at zero. Use `unknown`, a type, or a generic.
//
//   node scripts/check-no-any.mjs
import { readdir, readFile } from 'node:fs/promises';
import { dirname, join, relative } from 'node:path';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

const editor = dirname(dirname(fileURLToPath(import.meta.url)));

async function* sources(dir) {
  for (const entry of await readdir(dir, { withFileTypes: true })) {
    const path = join(dir, entry.name);
    if (entry.isDirectory()) yield* sources(path);
    else if (/\.(ts|tsx|mts|cts)$/.test(entry.name)) yield path;
  }
}

const found = [];
for (const path of [...(await Array.fromAsync(sources(join(editor, 'src')))), join(editor, 'vite.config.ts')]) {
  const text = await readFile(path, 'utf8');
  const kind = path.endsWith('x') ? ts.ScriptKind.TSX : ts.ScriptKind.TS;
  const file = ts.createSourceFile(path, text, ts.ScriptTarget.Latest, true, kind);
  const visit = node => {
    if (node.kind === ts.SyntaxKind.AnyKeyword) {
      const { line, character } = file.getLineAndCharacterOfPosition(node.getStart(file));
      found.push(`${relative(editor, path)}:${line + 1}:${character + 1}`);
    }
    ts.forEachChild(node, visit);
  };
  visit(file);
}

if (found.length > 0) {
  console.error(`check-no-any: ${found.length} explicit \`any\`:\n${found.map(site => `  ${site}`).join('\n')}`);
  process.exit(1);
}
console.log('check-no-any: no explicit `any`');

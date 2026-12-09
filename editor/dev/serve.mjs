// Dev only, not part of dist/. Serves editor/dist over http with the main-frame Content Security Policy
// and puts dev/fake-host.js in front of the bundle so a browser can play the Swift shell:
//   node dev/serve.mjs [port]        then open http://127.0.0.1:<port>/?lines=1200
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '..');
const dist = path.join(root, 'dist');
const port = Number(process.argv[2] ?? 4173);

// The basa://files and basa://embed origins cannot be satisfied by a plain http test.
const CSP =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; " +
  "img-src 'self' data: blob: https: basa://files; media-src 'self' blob: basa://files; " +
  'frame-src basa://embed https://www.youtube-nocookie.com; font-src \'self\' data:; connect-src \'self\'; ' +
  "object-src 'none'; base-uri 'none'; form-action 'none'";

const TYPES = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.json': 'application/json',
  '.wasm': 'application/wasm',
  '.woff2': 'font/woff2',
  '.woff': 'font/woff',
  '.ttf': 'font/ttf',
  '.svg': 'image/svg+xml',
  '.webp': 'image/webp',
};

createServer(async (request, response) => {
  const url = new URL(request.url ?? '/', 'http://localhost');
  let file;
  if (url.pathname === '/__dev/fake-host.js') file = path.join(root, 'dev', 'fake-host.js');
  else {
    const relative = decodeURIComponent(url.pathname === '/' ? '/index.html' : url.pathname);
    file = path.join(dist, relative);
    if (!file.startsWith(dist + path.sep)) {
      response.writeHead(403).end();
      return;
    }
  }
  try {
    let body = await readFile(file);
    if (file.endsWith('index.html'))
      body = Buffer.from(
        body.toString('utf8').replace('<script type="module"', '<script src="/__dev/fake-host.js"></script>\n    <script type="module"'),
      );
    response.writeHead(200, {
      'content-type': TYPES[path.extname(file)] ?? 'application/octet-stream',
      'content-security-policy': CSP,
      'x-content-type-options': 'nosniff',
      'cache-control': 'no-store',
    });
    response.end(body);
  } catch {
    response.writeHead(404).end('not found');
  }
}).listen(port, '127.0.0.1', () => console.log(`serving ${dist} on http://127.0.0.1:${port}/`));

// Share Android's document UI, styles, chunk loading and sanitization. The
// application only replaces Tauri's host transport at bundle time.
import { build } from 'vite';
import { mkdir, readFile, writeFile } from 'node:fs/promises';
import { resolve, dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] || join(here, 'build', 'reader'));
const transport = join(here, 'bridge.ts');
await mkdir(out, { recursive: true });
await build({
  configFile: false,
  root: here,
  publicDir: false,
  resolve: {
    alias: {
      '@tauri-apps/api/core': transport,
      '@tauri-apps/api/event': transport,
    },
  },
  build: {
    outDir: out,
    emptyOutDir: false,
    target: 'safari16',
    lib: {
      entry: join(here, '../src/android/main.ts'),
      name: 'JustMDReader',
      formats: ['iife'],
      fileName: () => 'reader.js',
      cssFileName: 'reader',
    },
  },
});
const base = await readFile(join(here, '../android/index.html'), 'utf8');
const logo = await readFile(join(here, '../../docs/brand/justmd-logo.svg'));
const css = await readFile(join(out, 'reader.css'), 'utf8');
const html = base
  .replace(/<script[^>]*src="\.\.\/src\/android\/main\.ts"><\/script>/, '')
  .replace('../../docs/brand/justmd-logo.svg', 'data:image/svg+xml;base64,' + logo.toString('base64'))
  .replace('</head>', `<meta http-equiv="Content-Security-Policy"
    content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
    <style>${css}
    .document { font-size: calc(var(--body-size) * var(--text-scale, 1)); }
    body { -webkit-text-size-adjust: 100%; }
    </style></head>`);
if (/<script\b/i.test(html) || html.includes('../../docs')) throw Error('Unexpected external reader resource');
await writeFile(join(out, 'reader.html'), html);

import { copyFile } from 'node:fs/promises';
import './build-wasm.mjs';

// The Sites runtime provides a compiled WebAssembly.Module to initSync.
await Bun.build({
  entrypoints: ['./handler.js'],
  target: 'browser',
  outdir: './dist/server',
  naming: 'index.js',
  loader: { '.html': 'text' },
  external: ['*.wasm'],
});
await copyFile('generated/wanderlog_client_bg.wasm', 'dist/server/wanderlog_client_bg.wasm');
// The Sites workflow reads drizzle/ and the owner's .openai/hosting.json at the project
// root. Neither the Site identity nor a copy of the owner's directory belongs in dist/.

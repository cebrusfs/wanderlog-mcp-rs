import { execFileSync } from 'node:child_process';
import { join, resolve } from 'node:path';
import { releaseEnv } from '../../../scripts/package-common.mjs';

// Only this build emits a cdylib. Native Cargo builds keep their normal library type.
const cwd = resolve(import.meta.dirname, '../../..');
const target = 'wasm32-unknown-unknown';
const { target_directory } = JSON.parse(execFileSync('cargo', [
  'metadata', '--locked', '--no-deps', '--format-version', '1',
], { cwd, encoding: 'utf8' }));
execFileSync('cargo', [
  'rustc', '--locked', '-p', 'wanderlog-client', '--lib', '--features', 'wasm',
  '--target', target, '--crate-type', 'cdylib', '--release',
], { cwd, stdio: 'inherit', env: releaseEnv(target_directory) });
execFileSync('wasm-bindgen', [
  '--target', 'web', '--no-typescript', '--out-dir', resolve(import.meta.dirname, '../generated'),
  join(target_directory, target, 'release', 'wanderlog_client.wasm'),
], { stdio: 'inherit' });

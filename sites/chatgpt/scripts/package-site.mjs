import assert from 'node:assert/strict';
import { copyFileSync, lstatSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { isDeepStrictEqual } from 'node:util';
import { packageMetadata, repo, run } from '../../../scripts/package-common.mjs';
import { thirdPartyNotices } from '../../../scripts/third-party-notices.mjs';

const site = resolve(import.meta.dirname, '..');
const manifest = '.openai/hosting.example.json';
const journal = 'drizzle/meta/_journal.json';
const migrations = ['0000_sessions'];
const files = [
  'INSTALL.md', manifest, journal, ...migrations.map(tag => `drizzle/${tag}.sql`),
  'dist/server/index.js', 'dist/server/wanderlog_client_bg.wasm',
];

// Stage individual files into an empty directory. A configured checkout and even an
// old dist/ can contain private data. Never archive either directory recursively.
export function archiveSite(source, archive, notices) {
  const staging = mkdtempSync(join(tmpdir(), 'wanderlog-site-stage-'));
  try {
    for (const path of [...files, 'LICENSE', 'NOTICE', 'PRIVACY.md']) {
      const root = realpathSync(files.includes(path) ? source : repo);
      const from = join(root, path);
      assert(lstatSync(from).isFile() && realpathSync(from) === from, `Unexpected file type: ${path}`);
      mkdirSync(dirname(join(staging, path)), { recursive: true });
      copyFileSync(from, join(staging, path));
    }
    function readJson(path) {
      try { return JSON.parse(readFileSync(join(staging, path), 'utf8')); }
      catch { throw new Error(`Invalid JSON in ${path}`); }
    }
    // Avoid printing private values in packaging logs even if the example was edited.
    assert(isDeepStrictEqual(readJson(manifest), {
      project_id: '<your-private-site-project-id>', capabilities: ['mcp'], d1: 'DB',
    }), 'Use only the unconfigured Site example');
    assert.deepEqual(readJson(journal).entries.map(entry => entry.tag), migrations,
      'Review new schema migrations before including them in the public Site package');
    writeFileSync(join(staging, 'THIRD_PARTY_NOTICES.txt'), notices);

    // zip updates existing files, so create the archive in the fresh staging area.
    const entries = [...files, 'LICENSE', 'NOTICE', 'PRIVACY.md', 'THIRD_PARTY_NOTICES.txt'];
    run('zip', ['-X', '-q', 'package.zip', ...entries], { cwd: staging });
    const zip = join(staging, 'package.zip');
    assert.deepEqual(run('unzip', ['-Z1', zip]).split('\n').sort(), entries.sort());
    run('unzip', ['-tq', zip]);
    copyFileSync(zip, archive);
  } finally {
    rmSync(staging, { recursive: true, force: true });
  }
}

if (import.meta.main) {
  const { name, version } = packageMetadata();
  run('bun', ['run', 'build'], { cwd: site, stdio: 'inherit', timeout: 600_000 });
  const notices = thirdPartyNotices(repo, 'wasm32-unknown-unknown', 'wanderlog-client', ['wanderlog-client/wasm']);
  const output = mkdtempSync(join(tmpdir(), `${name}-site-packages-`));
  const archive = join(output, `${name}-${version}-chatgpt-site.zip`);
  archiveSite(site, archive, notices.text);
  console.log(`Verified Site archive with notices for ${notices.count} crates: ${archive}`);
}

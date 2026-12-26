import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { randomBytes } from 'node:crypto';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { test } from 'node:test';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import { archiveSite } from './package-site.mjs';
import { settings } from '../vault.js';

test('only the public template ships, even from a configured project', async t => {
  const dir = mkdtempSync(join(tmpdir(), 'site package '));
  const source = join(dir, 'configured'), extracted = join(dir, 'installed');
  const archive = join(dir, 'site.zip');
  t.after(() => rmSync(dir, { recursive: true, force: true }));
  const template = '.openai/hosting.example.json';
  const runtime = ['dist/server/index.js', 'dist/server/wanderlog_client_bg.wasm'];
  const schema = ['drizzle/meta/_journal.json', 'drizzle/0000_sessions.sql'];
  for (const file of ['INSTALL.md', template, ...runtime, ...schema]) {
    mkdirSync(dirname(join(source, file)), { recursive: true });
    copyFileSync(file, join(source, file));
  }
  const marker = randomBytes(24).toString('hex');
  for (const path of ['.env', '.dev.vars', '.openai/hosting.json', 'dist/.openai/hosting.json',
    'dist/server/old.js', 'drizzle/backup.sql', '.sites-runtime/session.db', 'dist/server/index.js.map']) {
    mkdirSync(dirname(join(source, path)), { recursive: true });
    writeFileSync(join(source, path), marker);
  }
  archiveSite(source, archive, 'test notices');
  const entries = execFileSync('unzip', ['-Z1', archive], { encoding: 'utf8' }).trim().split('\n');
  assert.deepEqual(entries.sort(), ['INSTALL.md', template, ...runtime, ...schema,
    'PRIVACY.md', 'LICENSE', 'NOTICE', 'THIRD_PARTY_NOTICES.txt'].sort());
  execFileSync('unzip', ['-q', archive, '-d', extracted]);
  for (const file of entries) assert(!readFileSync(join(extracted, file)).includes(marker));
  for (const file of [...runtime, ...schema]) {
    assert.deepEqual(readFileSync(join(extracted, file)), readFileSync(file));
  }
  const config = JSON.parse(readFileSync(join(extracted, template)));
  assert.deepEqual(config.capabilities, ['mcp']);
  assert.equal(config.d1, 'DB');
  assert.equal(config.project_id, '<your-private-site-project-id>');

  await t.test('a customized example cannot be distributed accidentally', () => {
    writeFileSync(join(source, template), JSON.stringify({ ...config, project_id: marker }));
    assert.throws(() => archiveSite(source, archive, 'test notices'),
      error => /unconfigured Site/.test(error.message) && !error.message.includes(marker));
  });

  await t.test('extracted Worker boots with a fresh key and empty D1, without a developer login', async t => {
    const mf = new Miniflare(convertV4MiniflareOptions({
      compatibilityDate: '2026-07-01', cf: false, modulesRoot: extracted,
      d1Databases: [config.d1], bindings: { WANDERLOG_VAULT_KEY: randomBytes(32).toString('base64') },
      modules: [
        { type: 'ESModule', path: join(extracted, runtime[0]) },
        { type: 'CompiledWasm', path: join(extracted, runtime[1]) },
      ],
    }));
    t.after(() => mf.dispose());
    const db = await mf.getD1Database(config.d1);
    await db.prepare(readFileSync(join(extracted, schema[1]), 'utf8')).run();
    assert.equal(await db.prepare('SELECT COUNT(*) FROM wanderlog_sessions').first('COUNT(*)'), 0);
    const origin = 'https://new-owner.test';
    const headers = { 'oai-authenticated-user-id': 'new-owner', origin,
      'content-type': 'application/json', 'x-wanderlog-test': '1' };
    const request = (path, input) => mf.dispatchFetch(origin + path, {
      headers, ...(input && { method: 'POST', body: JSON.stringify(input) }),
    });
    assert.match(await (await request('/settings')).text(), /Wanderlog Integration/);
    assert.deepEqual(await (await request('/api/session')).json(),
      { connected: false, saved: null, edits: false, creation: false });
    for (const path of ['/lab', '/demo']) assert.equal((await request(path)).status, 404);
    assert.equal((await request('/probe', {})).status, 404);
    const rpc = async (method, params) => (await (await request('/mcp', { jsonrpc: '2.0', id: 1, method, params })).json()).result;
    const { tools } = await rpc('tools/list');
    assert.equal(tools.length, 9);
    const status = await rpc('tools/call', { name: 'connection_status' });
    assert.equal(status.isError, false);
    assert.ok(status.content[0].text.includes(origin));
  });
});

test('missing or malformed Site setup stops login before any upstream request', async t => {
  const fetch = t.mock.method(globalThis, 'fetch', () => { throw new Error('Unexpected request'); });
  for (const env of [{}, { DB: {} }, { DB: {}, WANDERLOG_VAULT_KEY: 'invalid!' },
    { DB: {}, WANDERLOG_VAULT_KEY: randomBytes(16).toString('base64') },
    { WANDERLOG_VAULT_KEY: randomBytes(32).toString('base64') }]) {
    await assert.rejects(settings(env, 'owner', { action: 'save', cookie: 'synthetic' }), { code: 'setup' });
  }
  assert.equal(fetch.mock.callCount(), 0);
});

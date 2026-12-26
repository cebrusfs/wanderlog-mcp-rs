import { currentUser, fail, normalizeCookie } from './service.js';

// D1 holds no plaintext cookie. Bind the ciphertext to this Site's authenticated principal.
const encoder = new TextEncoder();
const asBase64 = bytes => btoa(String.fromCharCode(...bytes));
const fromBase64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));

function vaultBytes(env) {
  if (!env.DB || typeof env.WANDERLOG_VAULT_KEY !== 'string') fail('setup');
  let bytes;
  try { bytes = fromBase64(env.WANDERLOG_VAULT_KEY); } catch { fail('setup'); }
  if (bytes.length !== 32) fail('setup');
  return bytes;
}

async function vaultKey(env) {
  return crypto.subtle.importKey('raw', vaultBytes(env), 'AES-GCM', false, ['encrypt', 'decrypt']);
}

function params(owner, iv) {
  return {name:'AES-GCM', iv, additionalData: encoder.encode('wanderlog-v1:' + owner)};
}

async function seal(key, owner, session) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const cipher = await crypto.subtle.encrypt(params(owner, iv), key, encoder.encode(JSON.stringify(session)));
  return asBase64(iv) + '.' + asBase64(new Uint8Array(cipher));
}

async function unseal(env, owner, row) {
  if (!row) fail('missing');
  const [iv, ciphertext] = row.sealed.split('.');
  const data = await crypto.subtle.decrypt(params(owner, fromBase64(iv)), await vaultKey(env), fromBase64(ciphertext));
  return JSON.parse(new TextDecoder().decode(data));
}

async function sessionRow(env, owner) {
  vaultBytes(env); // Report missing setup before offering the sign-in form.
  return env.DB.prepare('SELECT * FROM wanderlog_sessions WHERE owner=?').bind(owner).first();
}

function info(row) {
  return { connected: !!row, saved: row?.saved ?? null, edits: !!row?.edits, creation: !!row?.creation };
}

async function settings(env, owner, input) {
  switch (input.action) {
    case 'save': {
      const key = await vaultKey(env);
      const cookie = normalizeCookie(input.cookie);
      const uid = await currentUser(cookie);
      const sealed = await seal(key, owner, {cookie, uid});
      // Replacing a credential resets all write permissions.
      const saved = await env.DB.prepare(`INSERT INTO wanderlog_sessions(owner,sealed,stamp,saved)
        VALUES (?,?,?,?) ON CONFLICT(owner) DO UPDATE SET
        sealed=excluded.sealed,stamp=excluded.stamp,saved=excluded.saved,edits=0,creation=0
        WHERE lease_until < ?`).bind(owner,sealed,crypto.randomUUID(),Date.now(),Date.now()).run();
      if (!saved.meta.changes) fail('busy');
      break;
    }
    case 'permissions': {
      if (typeof input.edits !== 'boolean' || typeof input.creation !== 'boolean') fail('input');
      const result = await env.DB.prepare('UPDATE wanderlog_sessions SET edits=?,creation=?,stamp=? WHERE owner=? AND lease_until < ?')
        .bind(+input.edits,+input.creation,crypto.randomUUID(),owner,Date.now()).run();
      if (!result.meta.changes) fail('busy');
      break;
    }
    case 'verify': {
      const {cookie,uid} = await unseal(env, owner, await sessionRow(env,owner));
      if (await currentUser(cookie) !== uid) fail('expired');
      break;
    }
    case 'forget':
      await env.DB.prepare('DELETE FROM wanderlog_sessions WHERE owner=?').bind(owner).run();
      break;
    default: fail('input');
  }
  return info(await sessionRow(env,owner));
}

// Avoid concurrent commits across isolates. Never retry an unacknowledged write.
async function writeOnce(env, owner, row, creating, run) {
  if (!(creating ? row.creation : row.edits)) fail('disabled');
  const now = Date.now(), lease = crypto.randomUUID();
  const changed = await env.DB.prepare(`UPDATE wanderlog_sessions SET lease=?,lease_until=?
    WHERE owner=? AND stamp=? AND lease_until<? AND (?=0 OR last_create<?)`)
    .bind(lease,now+120000,owner,row.stamp,now,+creating,now-60000).run();
  if (!changed.meta.changes) fail('busy');
  try {
    return await run(async () => {
      const mark = await env.DB.prepare('UPDATE wanderlog_sessions SET last_create=? WHERE owner=? AND lease=?')
        .bind(Date.now(),owner,lease).run();
      if (!mark.meta.changes) fail('busy');
    });
  } finally {
    await env.DB.prepare('UPDATE wanderlog_sessions SET lease=NULL,lease_until=0 WHERE owner=? AND lease=?')
      .bind(owner,lease).run().catch(()=>{});
  }
}

export { info, sessionRow, settings, unseal, writeOnce };

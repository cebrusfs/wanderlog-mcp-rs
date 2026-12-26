import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { initSync, plan_edits, quote_data, rename, render_trip, valid_dates } from '../generated/wanderlog_client.js';

initSync({ module: readFileSync('generated/wanderlog_client_bg.wasm') });

test('Wasm preserves Unicode titles and produces the same JSON0 for both planning APIs', () => {
  const doc = { title: '北海道', overallVersion: 1 };
  const edits = [{ op: 'rename_trip', title: '札幌 🚆' }];
  const plan = JSON.parse(plan_edits(JSON.stringify({ doc, user_id: 1, edits })));
  assert.deepEqual(plan.op, JSON.parse(rename(doc.title, edits[0].title)));
  assert.deepEqual(plan.op[0].p, ['title']);
  assert.match(plan.summary[0], /札幌 🚆/);
  assert.match(render_trip(JSON.stringify({ id: 42, doc }), false), /北海道/);
  assert.equal(quote_data('a»\nb'), '«a› / b»');
});

test('invalid JS payloads throw recoverable errors and date bounds are inclusive', () => {
  for (const value of [null, [], 42, {}]) {
    assert.throws(() => plan_edits(JSON.stringify(value)), /missing edits/);
  }
  assert.throws(() => render_trip('{"id":1}', false), /missing trip document/);
  assert.equal(valid_dates('2026-01-01', '2026-03-31'), true);
  assert.equal(valid_dates('2026-01-01', '2026-04-01'), false);
  assert.equal(valid_dates('2026-02-29', '2026-03-01'), false);
  assert.equal(valid_dates('2026-03-02', '2026-03-01'), false);
});

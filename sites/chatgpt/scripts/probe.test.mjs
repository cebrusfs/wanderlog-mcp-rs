// All traffic is loopback. No credentials, hosted account or real trip required.
import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { once } from "node:events";
import { promisify } from "node:util";
import { Miniflare, convertV4MiniflareOptions } from "miniflare";
import ShareDB from "sharedb";
import { WebSocketServer } from "ws";
import WebSocketJSONStream from "@teamwork/websocket-json-stream";
import { TITLE, MARKER } from "../probe.mjs";

const key = "synthetictripkey";
const cookie = "synthetic-session";
const trip = { id: 12, keyType: "edit", title: TITLE, key };

test("Rust WASM → workerd → ShareDB 1.2 → fresh snapshot", async t => {
  const backend = new ShareDB();
  const connection = backend.connect();
  const doc = connection.get("TripPlans", key);
  await promisify(doc.create.bind(doc))({ title: TITLE, untouched: "日本" });
  const seen = [];
  doc.on("op", () => seen.push(doc.data.title));
  await promisify(doc.subscribe.bind(doc))();
  let trips = [trip], upgrades = 0, dropAck = false, interveneAt = -1;
  const server = createServer((req, res) => {
    if (req.url !== "/api/tripPlans/home" || req.headers.cookie !== "connect.sid=" + cookie) {
      res.writeHead(401).end();
      return;
    }
    res.end(JSON.stringify({ success: true, ownTripPlans: trips }));
  });
  const wss = new WebSocketServer({ noServer: true });
  // Let ShareDB discard the previous subscription before our test peer edits.
  const disconnected = () => Promise.all(
    [...wss.clients].map(ws => once(ws, "close", { signal: AbortSignal.timeout(3000) })),
  );
  server.on("upgrade", async (req, socket, head) => {
    assert.equal(req.url, "/api/tripPlans/wsOverall/" + key + "?clientSchemaVersion=2");
    assert.equal(req.headers.cookie, "connect.sid=" + cookie);
    assert.equal(req.headers.origin, "https://wanderlog.com");
    upgrades++;
    if (upgrades === interveneAt) {
      await disconnected();
      await promisify(doc.submitOp.bind(doc))([{ p: ["title"], od: MARKER, oi: "Tripmate" }]);
    }
    wss.handleUpgrade(req, socket, head, ws => {
      if (dropAck) {
        const send = ws.send.bind(ws);
        ws.send = (message, ...args) => {
          if (JSON.parse(message).a === "op") return ws.close();
          return send(message, ...args);
        };
      }
      backend.listen(new WebSocketJSONStream(ws));
    });
  });
  server.listen(0, "127.0.0.1");
  await once(server, "listening");
  const origin = "http://127.0.0.1:" + server.address().port;
  const mf = new Miniflare(convertV4MiniflareOptions({
    cf: false, compatibilityDate: "2026-07-01",
    modules: [
      { type: "ESModule", path: "test-worker.mjs", contents: `
          import { probe } from './probe.mjs';
          import { initSync, rename } from './generated/wanderlog_client.js';
          import wasm from './generated/wanderlog_client_bg.wasm';
          initSync({ module: wasm });
          export default {
            async fetch(req) {
              return Response.json(await probe(await req.json(), rename, "${origin}"));
            }
          };` },
      { type: "ESModule", path: "probe.mjs" },
      { type: "ESModule", path: "generated/wanderlog_client.js" },
      { type: "CompiledWasm", path: "generated/wanderlog_client_bg.wasm" },
    ],
  }));
  t.after(async () => {
    await mf.dispose();
    for (const ws of wss.clients) ws.terminate();
    wss.close();
    server.close();
    connection.close();
    backend.close();
  });

  async function run(overrides = {}) {
    const res = await mf.dispatchFetch("http://localhost/", {
      method: "POST", body: JSON.stringify({ action: "check", cookie, ...overrides }),
    });
    const body = await res.text();
    assert(!body.includes(cookie) && !body.includes(key));
    assert.equal(res.status, 200, body);
    return JSON.parse(body);
  }

  await t.test("invalid session, non-editable and ambiguous trips never open a socket", async () => {
    assert.equal((await run({ cookie: "bad\nvalue" })).stage, "input");
    assert.equal((await run({ cookie: "invalid" })).stage, "login");
    trips = [{ ...trip, keyType: "view" }];
    assert.equal((await run()).stage, "trip");
    trips = [trip, { ...trip, id: 15 }];
    assert.equal((await run()).stage, "trip");
    trips = [trip];
    assert.equal(upgrades, 0);
  });
  const initial = await run();
  assert.equal(initial.ok, true, JSON.stringify(initial));
  assert.equal(initial.version, doc.version);
  const write = { action: "roundtrip", id: trip.id, version: initial.version };
  await t.test("stale snapshot cannot write", async () => {
    const stale = await run({ ...write, version: initial.version + 1 });
    assert.equal(stale.stage, "revision");
    assert.equal(stale.writeAttempted, false);
    assert.deepEqual(seen, []);
  });
  await t.test("two title changes, two ACKs, and a fresh read after each edit", async () => {
    const count = upgrades;
    const result = await run(write);
    assert.equal(result.ok, true, JSON.stringify(result));
    assert.equal(upgrades - count, 3);
    assert.equal(result.version, initial.version + 2);
    assert.deepEqual(seen, [MARKER, TITLE]);
    assert.deepEqual(doc.data, { title: TITLE, untouched: "日本" });
    assert.equal((await run(write)).writeAttempted, false);
  });
  await t.test("lost ACK leaves an unknown outcome and never retries", async () => {
    dropAck = true;
    const count = upgrades;
    const result = await run({ ...write, version: doc.version });
    assert.equal(result.ok, false);
    assert.equal(result.stage, "ack");
    assert.equal(result.writeAttempted, true);
    assert.equal(upgrades, count + 1);
    assert.deepEqual(seen, [MARKER, TITLE, MARKER]);
  });
  await t.test("do not restore over a concurrent change", async () => {
    dropAck = false;
    await disconnected();
    await promisify(doc.submitOp.bind(doc))([{ p: ["title"], od: MARKER, oi: TITLE }]);
    interveneAt = upgrades + 2;
    const result = await run({ ...write, version: doc.version });
    assert.equal(result.ok, false);
    assert.equal(result.phase, "restore");
    assert.equal(result.stage, "revision");
    assert.equal(doc.data.title, "Tripmate");
  });
});

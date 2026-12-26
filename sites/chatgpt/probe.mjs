// Shared between the local workerd test and the owner-only Site.
// Only server code can choose the origin and the planner. No user-supplied URL, key or op.
export const TITLE = "Wanderlog PoC";
export const MARKER = "Wanderlog PoC · WebSocket";
const collection = "TripPlans";
const timeout = 10000;

function requireTrue(value) {
  if (!value) throw new Error("Probe stopped");
}

// One short-lived connection, with a fixed deadline per phase (including unrelated frames).
export async function visit(base, headers, key, report, expected, change) {
  const url = base + "/api/tripPlans/wsOverall/" + encodeURIComponent(key) + "?clientSchemaVersion=2";
  report.stage = "upgrade";
  const response = await fetch(url, {
    headers: { ...headers, Upgrade: "websocket", Origin: "https://wanderlog.com" },
    redirect: "manual", signal: AbortSignal.timeout(timeout),
  });
  const ws = response.webSocket;
  requireTrue(response.status === 101 && ws);

  return new Promise((resolve, reject) => {
    let timer, session, revision, done = false;
    function finish(ok, version) {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { ws.close(1000); } catch { /* peer already closed */ }
      if (ok) resolve(version);
      else reject(new Error("Unconfirmed phase"));
    }
    function send(stage, frame) {
      report.stage = stage;
      clearTimeout(timer);
      timer = setTimeout(() => finish(false), timeout);
      ws.send(JSON.stringify(frame));
    }
    ws.addEventListener("close", () => finish(false));
    ws.addEventListener("error", () => finish(false));
    ws.addEventListener("message", event => {
      if (done) return;
      try {
        const f = JSON.parse(event.data);
        requireTrue(!f.error && !("code" in f && !f.a));
        if (report.stage === "handshake") {
          if (f.a === "init") session = f.id;
          if (f.a !== "hs") return;
          session = f.id ?? session;
          requireTrue(typeof session === "string" && session.length > 0);
          send("subscribe", { a: "s", c: collection, d: key });
          return;
        }
        if (f.c !== collection || f.d !== key) return;
        if (report.stage === "subscribe" && f.a === "s") {
          revision = f.data?.v;
          requireTrue(Number.isSafeInteger(revision) && revision >= 0);
          report.stage = "revision";
          requireTrue(f.data.data && typeof f.data.data === "object");
          if (expected.title !== undefined) requireTrue(f.data.data.title === expected.title);
          requireTrue(expected.version === undefined || revision === expected.version);
          if (!change) return finish(true, revision);
          report.stage = "plan";
          const op = change.plan ? change.plan(f.data.data) : JSON.parse(change.rename(expected.title, change.to));
          if (!change.plan) requireTrue(op.length === 1 && op[0].t === "text0" && op[0].p?.length === 1 && op[0].p[0] === "title");
          if (!op.length) return finish(true, revision);
          report.writeAttempted = true;
          send("ack", { a: "op", c: collection, d: key, v: revision, seq: 1, x: {}, op });
          return;
        }
        if (report.stage === "ack" && f.a === "op" && f.src === session && f.seq === 1 && !("op" in f)) {
          requireTrue(f.v === revision);
          finish(true, revision + 1);
        }
      } catch {
        finish(false);
      }
    });
    try {
      ws.accept();
      send("handshake", { a: "hs", id: null, protocol: 1, protocolMinor: 2 });
    } catch {
      finish(false);
    }
  });
}

// Return only numeric references and fixed status codes. Even an upgrade error can contain a key.
export async function probe(input, rename, base = "https://wanderlog.com") {
  const report = { ok: false, stage: "input", phase: "check", writeAttempted: false };
  try {
    const write = input.action === "roundtrip";
    requireTrue(input.action === "check" || write);
    requireTrue(typeof input.cookie === "string");
    const cookie = input.cookie.trim().replace(/^connect\.sid=/, "").split(";")[0];
    requireTrue(/^[!#-+\--:<-\[\]-~]{1,4096}$/.test(cookie));
    if (write) {
      requireTrue(Number.isSafeInteger(input.id) && Number.isSafeInteger(input.version) && input.version >= 0);
    }
    const headers = { Cookie: "connect.sid=" + cookie };
    report.stage = "login";
    const response = await fetch(base + "/api/tripPlans/home", {
      headers, redirect: "manual", signal: AbortSignal.timeout(timeout),
    });
    requireTrue(response.ok);
    const body = await response.json();
    requireTrue(body.success === true && Array.isArray(body.ownTripPlans));
    report.stage = "trip";
    const candidates = body.ownTripPlans.filter(t => t.title === TITLE && t.keyType === "edit");
    requireTrue(candidates.length === 1);
    const { id, key } = candidates[0];
    requireTrue(Number.isSafeInteger(id) && id > 0 && typeof key === "string" && /^[a-z]{10,20}$/.test(key));
    requireTrue(!write || input.id === id);
    report.id = id;
    const read = (expected, change) => visit(base, headers, key, report, expected, change);
    if (write) {
      report.phase = "rename";
      const changed = await read({ title: TITLE, version: input.version }, { rename, to: MARKER });
      report.phase = "restore";
      const restored = await read({ title: MARKER, version: changed }, { rename, to: TITLE });
      report.phase = "verify";
      report.version = await read({ title: TITLE, version: restored });
    } else {
      report.version = await read({ title: TITLE });
    }
    report.stage = "done";
    report.ok = true;
  } catch {
    // Never propagate a server message, URL, response body, or session.
  }
  return report;
}

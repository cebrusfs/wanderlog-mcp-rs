// Local presentation and Rust planning only. Never accept a cookie in preview.
import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { initSync, rename } from '../generated/wanderlog_client.js';
import { TITLE, MARKER } from '../probe.mjs';
initSync({module: readFileSync('generated/wanderlog_client_bg.wasm')});
createServer((req, res) => {
  if (req.method === 'GET' && ['/', '/settings', '/lab'].includes(req.url)) {
    res.writeHead(200, { 'content-type':'text/html; charset=utf-8' });
    return res.end(readFileSync(req.url === '/lab' ? 'lab.html' : 'index.html'));
  }
  if (req.method === 'GET' && req.url === '/api/session') { res.writeHead(200, {'content-type':'application/json'}); return res.end(JSON.stringify({connected:false,edits:false,creation:false})); }
  if (req.method === 'GET' && req.url === '/demo') {
    res.writeHead(200, { 'content-type':'application/json' });
    return res.end(JSON.stringify({ops:[JSON.parse(rename(TITLE, MARKER)),JSON.parse(rename(MARKER,TITLE))]}));
  }
  res.writeHead(403);
  res.end('{"stage":"site"}');
}).listen(Number((process.argv.includes("--port") && process.argv[process.argv.indexOf("--port")+1]) || process.env.PORT || 4173), '127.0.0.1');

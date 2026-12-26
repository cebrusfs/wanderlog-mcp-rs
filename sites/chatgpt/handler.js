import compiled from './wanderlog_client_bg.wasm';
import { initSync, rename } from './generated/wanderlog_client.js';
import html from './index.html';
import lab from './lab.html';
import { secure, respond } from './http.js';
import { TITLE, MARKER, probe } from './probe.mjs';
import { SafeError } from './service.js';
import { info, sessionRow, settings } from './vault.js';
import { rpc } from './mcp.js';

initSync({ module: compiled });
const page=body=>new Response(body,{headers:{...secure,'content-type':'text/html; charset=utf-8'}});
export default {
  async fetch(request,env) {
    const {pathname, origin:siteOrigin}=new URL(request.url);
    const owner=request.headers.get('oai-authenticated-user-id');
    const origin=request.headers.get('origin');
    const mcp=pathname==='/mcp';
    // The diagnostic write uses a disposable login outside normal permission grants.
    const diagnostics=owner && env.WANDERLOG_ENABLE_PROBE==='1';
    try {
      if(request.method==='GET') {
        if(pathname==='/'||pathname==='/settings') return page(html);
        if(diagnostics && pathname==='/lab') return page(lab);
        if(diagnostics && pathname==='/demo') return respond({ops:[JSON.parse(rename(TITLE,MARKER)),JSON.parse(rename(MARKER,TITLE))]});
        if(pathname==='/api/session' && owner) return respond(info(await sessionRow(env,owner)));
        if(mcp) return new Response(null,{status:405,headers:{Allow:'POST'}});
        return respond({stage:'site'},owner?404:403);
      }
      if(request.method!=='POST') return respond({},405);
      if(!mcp && (!owner || origin!==siteOrigin || request.headers.get('x-wanderlog-test')!=='1')) return respond({stage:'site'},403);
      if(mcp && origin && ![siteOrigin,'https://chatgpt.com'].includes(origin)) return respond({},403);
      if(request.headers.get('content-type')?.split(';')[0].trim()!=='application/json') return respond({stage:'input'},415);
      const max=mcp?160000:8192;
      if(Number(request.headers.get('content-length'))>max) return respond({stage:'input'},413);
      const raw=await request.text();
      if(raw.length>max) return respond({stage:'input'},413);
      let input;
      try {input=JSON.parse(raw);} catch {
        return mcp?respond({jsonrpc:'2.0',id:null,error:{code:-32700,message:'Parse error'}},400):respond({stage:'input'},400);
      }
      if(mcp) return await rpc(input,env,owner,siteOrigin);
      if(pathname==='/api/session') return respond(await settings(env,owner,input));
      if(diagnostics && pathname==='/probe') return respond(await probe(input,rename));
      return respond({},404);
    } catch(e) {
      const error=e instanceof SafeError?e:new SafeError('service');
      return respond({stage:error.code,message:error.message},['service','setup'].includes(error.code)?503:400);
    }
  },
};

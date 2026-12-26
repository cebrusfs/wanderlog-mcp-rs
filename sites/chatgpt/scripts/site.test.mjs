// Run against a local fixture only. No live requests or user credentials.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { once } from 'node:events';
import { randomBytes } from 'node:crypto';
import { createServer } from 'node:http';
import { promisify } from 'node:util';
import { setTimeout as delay } from 'node:timers/promises';
import { Script } from 'node:vm';
import { Miniflare, convertV4MiniflareOptions } from 'miniflare';
import ShareDB from 'sharedb';
import { WebSocketServer } from 'ws';
import JSONStream from '@teamwork/websocket-json-stream';

const origin='https://wanderlog.test';
const key='uniquetripsecret',cookie='simulated%3Asession';
const headers={'content-type':'application/json',origin,'x-wanderlog-test':'1','oai-authenticated-user-id':'owner1'};
const fixture={title:'Hokkaido',overallVersion:1,itinerary:{sections:[]}};
let created=0;
test('Private Site on workerd with D1 and a real ShareDB server',async t=>{
  const backend=new ShareDB(),conn=backend.connect();
  const doc=conn.get('TripPlans',key);
  await promisify(doc.create.bind(doc))(fixture);
  await promisify(doc.subscribe.bind(doc))();
  const requests=[], searches=[], finished=[], batches=[];
  const invalidPlaces=new Map();
  const user='/api/user', home='/api/tripPlans/home', trip='/api/tripPlans/'+key, autocomplete='/api/placesAPI/autocomplete/v2';
  const details='/api/placesAPI/getPlaceDetails/v2', multi='/api/placesAPI/getMultiplePlaceDetails';
  const expectRequests=(...paths)=>assert.deepEqual(requests.splice(0).sort(),paths.sort());
  let active=0, maxActive=0, beforeReply, beforeTrip, rateLimited, omittedPlace, tripVisible=true, upgrades=0;
  const server=createServer(async(req,res)=>{
    if(!['connect.sid='+cookie,'connect.sid='+cookie+'2'].includes(req.headers.cookie)) {res.writeHead(401).end();return;}
    const {pathname:path,searchParams}=new URL(req.url,origin);
    requests.push(path);
    const place={name:'Coffee',place_id:'abc_789',rating:4.2};
    const detailsFor=id=>({...place,place_id:id,...invalidPlaces.get(id)});
    if(path===autocomplete){
      const {input,location,sessiontoken}=JSON.parse(searchParams.get('request'));
      searches.push({input,location,sessiontoken,completed:finished.length});
      maxActive=Math.max(maxActive,++active);
      await beforeReply?.(input);
      active--;
      finished.push(input);
      if(input===rateLimited){
        const retryAfter=input==='again'?new Date(now+17000).toUTCString():'60';
        res.writeHead(429,{'Retry-After':retryAfter}).end();
        return;
      }
      res.end(JSON.stringify({success:true,data:[{...place,description:'Coffee '+input}]}));
      return;
    }
    if(path===multi){
      const ids=searchParams.getAll('placeIds[]');
      batches.push(ids);
      const data=ids.filter(id=>id!==omittedPlace).map(detailsFor);
      res.end(JSON.stringify({success:true,data}));
      return;
    }
    const routes={
      [user]:{user:{id:101}},
      [home]:{ownTripPlans:tripVisible?[{id:42,key,keyType:'edit',title:'Hokkaido '+cookie+' '+key}]:[]},
      [trip]:{tripPlan:{...doc.data,overallVersion:doc.version},resources:{geo:{latitude:44,longitude:141}}},
      [details]:{data:detailsFor(searchParams.get('placeId'))},
      '/api/places/metadata':{data:[{description:'A café'}]},
      '/api/geo/autocomplete/Kyoto':{data:[{id:123}]},
      '/api/tripPlans':{data:{id:4242,key:'synthetictripkey'}}
    };
    if(path==='/api/tripPlans'){created++;assert.equal(req.method,'POST');}
    if(!routes[path]){res.writeHead(404).end();return;}
    if(path===trip)await beforeTrip?.(routes[trip]);
    res.end(JSON.stringify({success:true,...routes[path]}));
  });
  const wss=new WebSocketServer({noServer:true});
  server.on('upgrade',(req,socket,head)=>{
    upgrades++;
    assert.equal(req.url,'/api/tripPlans/wsOverall/'+key+'?clientSchemaVersion=2');
    assert.equal(req.headers.cookie,'connect.sid='+cookie);
    assert.equal(req.headers.origin,'https://wanderlog.com');
    wss.handleUpgrade(req,socket,head,ws=>backend.listen(new JSONStream(ws)));
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  // Route every Worker fetch (including WebSocket upgrades) to the loopback fixture.
  // Keep the test clock in the fixture. Do not depend on Bun's generated variable names.
  let now=Date.now();
  const harness=`
    import handler, { setTestTime } from './index.js';
    export default { fetch(request, env, ctx) {
      setTestTime(Number(request.headers.get('x-test-now')));
      return handler.fetch(request, env, ctx);
    } };
  `;
  const code = `
    let testTime;
    export function setTestTime(time) { testTime = time; }
    class Date extends globalThis.Date { static now() { return testTime; } }
    const fetch = (url, init) => {
      const target = new URL(url);
      if (target.origin !== "https://wanderlog.com") throw Error("Unexpected upstream");
      return globalThis.fetch("http://127.0.0.1:${server.address().port}" + target.pathname + target.search, init);
    };
  ` + readFileSync('dist/server/index.js','utf8');
  const mf=new Miniflare(convertV4MiniflareOptions({
    compatibilityDate:'2026-07-01',cf:false,
    d1Databases:['DB'],bindings:{WANDERLOG_VAULT_KEY:randomBytes(32).toString('base64'),WANDERLOG_ENABLE_PROBE:'1'},
    modules:[
      {type:'ESModule',path:'dist/server/harness.js',contents:harness},
      {type:'ESModule',path:'dist/server/index.js',contents:code},
      {type:'CompiledWasm',path:'dist/server/wanderlog_client_bg.wasm'},
    ],
  }));
  t.after(async()=>{await mf.dispose();for(const ws of wss.clients)ws.terminate();wss.close();server.close();conn.close();backend.close();});
  const db=await mf.getD1Database('DB');
  await db.prepare(readFileSync('drizzle/0000_sessions.sql','utf8')).run();
  const api=async(path,data,h=headers)=>{
    const res=await mf.dispatchFetch(origin+path,{method:data?'POST':'GET',headers:{'content-type':'application/json',...h,'x-test-now':String(now)},body:data?JSON.stringify(data):undefined});
    const raw=await res.text();
    for (const privateValue of [key,cookie,decodeURIComponent(cookie)]) assert(!raw.includes(privateValue));
    return {status:res.status,obj:JSON.parse(raw)};
  };
  const config=async(data,h)=>(await api('/api/session',data,h)).obj;
  const rpc=async(method,params,h)=>(await api('/mcp',{jsonrpc:'2.0',id:1,method,params},h)).obj.result;
  const call=async(name,args={},h)=>rpc('tools/call',{name,arguments:args},h);
  const success=async(...input)=>{
    const response=await call(...input);
    assert.equal(response.isError,false,JSON.stringify(response));
    return response.content[0].text;
  };
  await t.test('settings, probe page and independent tool discovery',async()=>{
    for(const path of ['/','/settings','/lab']){
      const page=await (await mf.dispatchFetch(origin+path,{headers})).text();
      if(path!=='/lab') {
        assert.equal(page,readFileSync('index.html','utf8'));
        assert.match(page,/<title>Wanderlog Integration/);
      }
      new Script(page.split('<script>')[1].split('</script>')[0]);
    }
    assert.equal((await api('/demo')).obj.ops.length,2);
    assert.equal((await api('/lab',null,{})).status,403);
    assert.ok((await rpc('server/discover',{},{})).supportedVersions.includes('2026-07-28'));
    const {instructions,serverInfo}=await rpc('initialize',{},{});
    assert.equal(serverInfo.title,'Wanderlog Integration');
    assert.match(instructions,/search_places_batch.*preview_edits once.*apply_edits once.*base_revision/);
    const {tools}=await rpc('tools/list',{},{});
    assert.equal(tools.length,9);
    assert.equal(tools.find(tool=>tool.name==='search_places_batch')?.annotations.readOnlyHint,true);
    assert((await call('list_trips',{},{})).isError);
    const status = await success('connection_status');
    assert.match(status, /尚未/);
    assert.ok(status.endsWith(origin + '/'));
    assert.equal((await api('/mcp', { jsonrpc:'2.0', id:2, method:'tools/list' },
      { ...headers, origin:'https://other.example' })).status, 403);
    assert((await call('list_trips',{cookie})).isError);
  });
  await t.test('authenticated save, encrypted row, CSRF protection and isolation',async()=>{
    const save={action:'save',cookie:'connect.sid='+cookie};
    for(const h of [{...headers,origin:'https://other.example'},{...headers,'oai-authenticated-user-id':''}])
      assert.equal((await api('/api/session',save,h)).status,403);
    const status=await config(save);
    assert(status.connected,JSON.stringify(status));
    assert(!status.edits&&!status.creation);
    const row=await db.prepare('SELECT * FROM wanderlog_sessions').first();
    assert(!JSON.stringify(row).includes(cookie));
    assert.equal((await config({action:'save',cookie:'bad'})).stage,'expired');
    assert((await config({action:'verify'})).connected);
    const other={...headers,'oai-authenticated-user-id':'someone-else'};
    assert.equal((await config(null,other)).connected,false);
    assert((await call('list_trips',{},other)).isError);
    await db.prepare('INSERT INTO wanderlog_sessions(owner,sealed,stamp,saved) VALUES (?,?,?,1)').bind('someone-else',row.sealed,'x').run();
    assert((await call('list_trips',{},other)).isError);
    assert.match(await success('connection_status'),/已連線/);
  });
  const edit={trip_id:42,base_revision:1,edits:[{op:'rename_trip',title:'Sapporo'}]};
  const batch='search_places_batch';
  const freshLogin=async owner=>{
    const h={...headers,'oai-authenticated-user-id':owner};
    assert((await config({action:'save',cookie},h)).connected);
    return h;
  };
  // Finish a second operation while the first pair is in flight, before round two.
  const holdFirstPair=async(h,queries,during)=>{
    const arrived=Promise.withResolvers(),release=Promise.withResolvers();
    const waiting=new Set(queries.slice(0,2));
    beforeReply=input=>{
      if(!waiting.delete(input))return;
      if(!waiting.size)arrived.resolve();
      return release.promise;
    };
    const guard=setTimeout(()=>arrived.reject(Error('first pair did not arrive')),5000);
    const pending=call(batch,{queries},h);
    let result;
    try {
      await arrived.promise;
      await during();
    } finally {
      clearTimeout(guard);
      beforeReply=undefined;
      release.resolve();
      result=await pending;
    }
    assert.equal(result.isError,false,JSON.stringify(result));
    assert.deepEqual(result.content[0].text.match(/Coffee \w+/g),queries.map(q=>'Coffee '+q));
  };
  const uuidV4=/^[\da-f]{8}-[\da-f]{4}-4[\da-f]{3}-[89ab][\da-f]{3}-[\da-f]{12}$/i;
  await t.test('read-only searches run in pairs and preserve order despite reversed responses',async()=>{
    const queries=['tea','mint','cake','latte','soba'];
    // Hold both first-wave requests until both arrive, then let the second finish first.
    const pair=Promise.withResolvers();
    const guard=setTimeout(pair.resolve,1000);
    beforeReply=async input=>{
      if(input!=='tea' && input!=='mint')return;
      if(active===2)pair.resolve();
      await pair.promise;
      if(input==='tea')await delay(25);
    };
    requests.length=0;
    let result;
    try {result=await success(batch,{queries,trip_id:42});}
    finally {beforeReply=undefined;clearTimeout(guard);}
    expectRequests(user,home,trip,...Array(5).fill(autocomplete));
    assert.equal(maxActive,2);
    assert.deepEqual(finished.slice(0,2),['mint','tea']);
    for(const {input,completed} of searches) assert.ok(completed>=2*Math.floor(queries.indexOf(input)/2));
    assert.deepEqual(result.match(/Coffee \w+/g),queries.map(q=>'Coffee '+q));
    const token=searches[0].sessiontoken;
    assert.match(token,uuidV4);
    assert(searches.every(s=>s.sessiontoken===token));
    for(const {location} of searches) assert.deepEqual(location,{latitude:44,longitude:141});
    assert.equal(await success(batch,{queries,trip_id:42}),result);
    expectRequests(user,home);
    searches.length=0;
    const repeated=await success(batch,{queries:[' park ','museum','park','tea'],trip_id:42});
    assert.deepEqual(repeated.match(/Coffee \w+/g),['Coffee park','Coffee museum','Coffee park','Coffee tea']);
    assert.deepEqual(searches.map(s=>s.input).sort(),['museum','park']);
    expectRequests(user,home,autocomplete,autocomplete);
    await success('search_places',{trip_id:42,query:'park'});
    expectRequests(user,home);
    await success('search_places',{query:'park'});
    expectRequests(user,home,autocomplete);
    await success(batch,{queries:['park']});
    expectRequests(user,home);
    assert.deepEqual(searches.at(-1).location,{latitude:0,longitude:0});
    assert(searches.every(s=>s.sessiontoken===token));
    tripVisible=false;
    try {assert((await call(batch,{queries,trip_id:42})).isError);}
    finally {tripVisible=true;}
    expectRequests(user,home);
    searches.length=0;
    for(const invalid of [[],[...queries,'six'],['x','  '],['x'.repeat(301)],['x',1]])
      assert((await call(batch,{queries:invalid})).isError);
    assert.equal(searches.length,0);
    expectRequests();
    const safe=await success(batch,{queries:['»\nCheck '+key,'mango']});
    assert.match(safe,/› \/ Check \[redacted\]/);
    assert.match(safe,/\[2\] «mango»/);
  });
  await t.test('session tokens last 175 seconds and are isolated like results by owner and settings',async()=>{
    const args={query:'scope'};
    searches.length=0;
    await success('search_places',args);
    const other={...headers,'oai-authenticated-user-id':'owner2'};
    for(const change of [{action:'save',cookie},{action:'permissions',edits:true,creation:false},{action:'save',cookie:cookie+'2'}]){
      assert((await config(change,other)).connected);
      const before=searches.length;
      await success('search_places',args,other);
      await success('search_places',args,other);
      assert.equal(searches.length,before+1);
    }
    for(const s of searches)assert.match(s.sessiontoken,uuidV4);
    assert.equal(new Set(searches.map(s=>s.sessiontoken)).size,4);
    const token=searches.at(-1).sessiontoken;
    now+=174999;
    await success(batch,{queries:['before']},other);
    assert.equal(searches.at(-1).sessiontoken,token);
    now+=2;
    await success('search_places',{query:'after'},other);
    assert.notEqual(searches.at(-1).sessiontoken,token);
    assert.match(searches.at(-1).sessiontoken,uuidV4);
  });
  await t.test('429 stops later pairs, retains successful hits and enforces Retry-After per settings stamp',async()=>{
    const h={...headers,'oai-authenticated-user-id':'limited'};
    assert((await config({action:'save',cookie},h)).connected);
    searches.length=0;
    rateLimited='retry';
    beforeReply=async input=>{if(input==='paired')await delay(25);};
    try {assert((await call(batch,{queries:['retry','paired','skip','skip2']},h)).isError);}
    finally {beforeReply=undefined;rateLimited=undefined;}
    assert.equal(active,0);
    assert.deepEqual(searches.map(s=>s.input).sort(),['paired','retry']);
    assert.match(await success('search_places',{query:'paired'},h),/Coffee paired/);
    assert((await call('search_places',{query:'retry'},h)).isError);
    now+=59000;
    const blocked=await call(batch,{queries:['other']},h);
    assert(blocked.isError);
    assert.match(blocked.content[0].text,/請在 1 秒後再試/);
    assert.equal(searches.length,2);
    now+=2000;
    assert.match(await success('search_places',{query:'retry'},h),/Coffee retry/);
    assert.equal(searches.length,3);
    rateLimited='again';
    try {
      const dated=await call('search_places',{query:'again'},h);
      assert(dated.isError);
      assert.match(dated.content[0].text,/請在 17 秒後再試/);
    }
    finally {rateLimited=undefined;}
    assert((await config({action:'permissions',edits:true,creation:false},h)).edits);
    assert.match(await success('search_places',{query:'again'},h),/Coffee again/);
    assert.equal(searches.length,5);
  });
  for(const limited of [false,true])await t.test('a later round reuses an overlapping search '+(limited?'during cooldown':'without a duplicate request'),async()=>{
    const h=await freshLogin('overlap-'+limited);
    searches.length=0;
    await holdFirstPair(h,['slow1','slow2','common','common'],async()=>{
      if(!limited)return success('search_places',{query:'common'},h);
      rateLimited='throttled';
      try {
        const peer=await call(batch,{queries:['common','throttled']},h);
        assert(peer.isError);
        assert.match(peer.content[0].text,/請在 60 秒後再試/);
      } finally {rateLimited=undefined;}
    });
    const expected=['common','slow1','slow2'];
    if(limited)expected.push('throttled');
    assert.deepEqual(searches.map(s=>s.input).sort(),expected);
  });
  await t.test('a late search response cannot overwrite a newer get_trip location',async()=>{
    const h=await freshLogin('geo-overlap');
    const arrived=Promise.withResolvers(),release=Promise.withResolvers();
    const guard=setTimeout(()=>arrived.reject(Error('location request did not arrive')),5000);
    beforeTrip=payload=>{
      beforeTrip=undefined;
      payload.resources.geo.latitude=35;
      arrived.resolve();
      return release.promise;
    };
    searches.length=0;
    const pending=call('search_places',{query:'park',trip_id:42},h);
    try {
      await arrived.promise;
      await success('get_trip',{trip_id:42},h);
    } finally {
      clearTimeout(guard);
      beforeTrip=undefined;
      release.resolve();
    }
    assert.equal((await pending).isError,false);
    await success('search_places',{query:'museum',trip_id:42},h);
    assert.deepEqual(searches.map(s=>s.location.latitude),[44,44]);
  });
  await t.test('autocomplete rotates a token that expires between rounds',async()=>{
    const h=await freshLogin('token-boundary');
    await success('search_places',{query:'start'},h);
    const token=searches.at(-1).sessiontoken;
    now+=174999;
    searches.length=0;
    await holdFirstPair(h,['early1','early2','late1','late2'],async()=>{
      now+=2;
      // Update the test isolate's clock while the original tool call is suspended.
      await rpc('ping',{},h);
    });
    assert.equal(searches.length,4);
    assert.deepEqual(searches.slice(0,2).map(s=>s.sessiontoken),[token,token]);
    const rotated=searches[2].sessiontoken;
    assert.match(rotated,uuidV4);
    assert.notEqual(rotated,token);
    assert.equal(searches[3].sessiontoken,rotated);
  });
  await t.test('a Places cooldown survives eviction from the four-login result cache',async()=>{
    const h=await freshLogin('limited-eviction');
    rateLimited='limited';
    try {assert((await call('search_places',{query:'limited'},h)).isError);}
    finally {rateLimited=undefined;}
    for(let i=0;i<5;i++){
      const other=await freshLogin('evict-'+i);
      await success('search_places',{query:'unrelated'},other);
    }
    now+=1000;
    requests.length=0;
    const blocked=await call('search_places',{query:'blocked'},h);
    assert(blocked.isError);
    assert.match(blocked.content[0].text,/請在 59 秒後再試/);
    expectRequests(user,home);
    now+=59000;
    await success('search_places',{query:'blocked'},h);
    expectRequests(user,home,autocomplete);
  });
  await t.test('all reads and Rust preview, writes off by default',async()=>{
    assert.match(await success('list_trips'),/Hokkaido/);
    assert.match(await success('get_trip',{trip_id:42}),/Hokkaido/);
    assert.match(await success('search_places',{query:'tea',trip_id:42}),/Coffee/);
    requests.length=0;
    assert.match(await success('get_place',{place_id:'abc_789'}),/Coffee/);
    expectRequests(user,home,details);
    assert.match(await success('get_place',{place_id:'abc_789'}),/Coffee/);
    expectRequests(user,home);
    assert.match(await success('get_place',{place_id:'abc_789',trip_id:42}),/café/);
    requests.length=0;
    assert.match(await success('preview_edits',edit),/Sapporo/);
    expectRequests(user,home,trip);
    assert.match(await success('preview_edits',{trip_id:42,edits:[{op:'add_list',heading:'Places'},{op:'add_place',section:'Places',place_id:'abc_789'}]}),/Coffee/);
    expectRequests(user,home,trip);
    assert((await call('apply_edits',edit)).isError);
    assert((await call('create_trip',{destination:'Kyoto'})).isError);
    assert.equal(doc.version,1);
    assert.equal(created,0);
  });
  await t.test('separate write grants and revision guard',async()=>{
    assert((await config({action:'permissions',edits:true,creation:false})).edits);
    assert((await call('create_trip',{destination:'Kyoto'})).isError);
    assert((await call('apply_edits',{...edit,base_revision:null})).isError);
    await success('search_places',{query:'tea',trip_id:42});
    requests.length=0;
    assert.match(await success('apply_edits',edit),/revision 2/);
    expectRequests(user,home);
    assert((await call('preview_edits',edit)).isError);
    assert((await call('apply_edits',edit)).isError);
    assert.equal(doc.version,2);
  });
  const addPlace=place_id=>({op:'add_place',section:'Coffee stops',place_id});
  await t.test('an eleven-place preview uses batches of ten and one, then apply reuses the results',async()=>{
    const ids=Array.from({length:11},(_,i)=>'place_'+i);
    const edits=[{op:'add_list',heading:'Coffee stops'},...ids.map(addPlace)];
    const args={trip_id:42,edits,base_revision:2};
    requests.length=batches.length=0;
    assert.match(await success('preview_edits',args),/base_revision 2/);
    expectRequests(user,home,trip,multi,multi);
    assert.deepEqual(batches,[ids.slice(0,10),ids.slice(10)]);
    assert.match(await success('apply_edits',args),/revision 3/);
    expectRequests(user,home);
    assert.equal(doc.data.itinerary.sections[0].blocks.length,11);
    assert((await call('apply_edits',args)).isError);
    expectRequests(user,home);
    assert.equal(doc.version,3);
  });
  await t.test('incomplete details prevent a write and only missing IDs need a new lookup',async()=>{
    const args={trip_id:42,base_revision:3,edits:['place_0','fresh','missing'].map(addPlace)};
    const before=upgrades;
    requests.length=batches.length=0;
    omittedPlace='missing';
    try {assert((await call('apply_edits',args)).isError);}
    finally {omittedPlace=undefined;}
    expectRequests(user,home,multi);
    assert.deepEqual(batches,[['fresh','missing']]);
    assert.equal(upgrades,before);
    assert.equal(doc.version,3);
    assert.match(await success('preview_edits',args),/base_revision 3/);
    expectRequests(user,home,multi,trip);
    assert.deepEqual(batches.at(-1),['missing']);
    assert.match(await success('apply_edits',args),/revision 4/);
    expectRequests(user,home);
    assert.equal(doc.data.itinerary.sections[0].blocks.length,14);
  });
  for(const bulk of [false,true])for(const wrong of [false,true]){
    const kind=bulk?'bulk':'single';
    await t.test(kind+' details reject '+(wrong?'the wrong ID':'a blank name')+' before caching or writing',async()=>{
      const id=kind+(wrong?'_wrong':'_blank'),other=id+'_other';
      const before=upgrades,revision=doc.version;
      const args={trip_id:42,base_revision:revision,edits:[addPlace(id)]};
      requests.length=0;
      invalidPlaces.set(id,wrong?{place_id:other}:{name:'  '});
      try {
        const rejected=bulk?await call('apply_edits',args):await call('get_place',{place_id:id});
        assert(rejected.isError);
      } finally {invalidPlaces.delete(id);}
      expectRequests(user,home,bulk?multi:details);
      assert.equal(upgrades,before);
      assert.equal(doc.version,revision);
      for(const place_id of wrong?[id,other]:[id]){
        assert.match(await success('get_place',{place_id}),/Coffee/);
        expectRequests(user,home,details);
      }
    });
  }
  await t.test('creation requires a separate grant and respects its cooldown',async()=>{
    assert((await config({action:'permissions',edits:false,creation:true})).creation);
    assert((await call('create_trip',{destination:'Kyoto',start_date:'invalid'})).isError);
    assert.equal(created,0);
    assert.match(await success('create_trip',{destination:'Kyoto'}),/4242/);
    assert((await call('create_trip',{destination:'Kyoto'})).isError);
    assert.equal(created,1);
  });
  await t.test('replace resets grants and disconnect invalidates new requests',async()=>{
    assert.equal((await config({action:'save',cookie})).creation,false);
    assert.equal((await config({action:'forget'})).connected,false);
    assert((await call('list_trips')).isError);
    assert.equal(await db.prepare("SELECT * FROM wanderlog_sessions WHERE owner='owner1'").first(),null);
  });
});

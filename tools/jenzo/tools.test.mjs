import test from 'node:test';
import assert from 'node:assert/strict';
import { pairing } from './remote.mjs';
import { seal, unseal } from './vault.mjs';
import { workflow, client, publicLink } from './sdk.mjs';

test('one-time pairing expires and stops after five failures',()=>{
  let now=0;
  const a=pairing(()=>now);
  const token=a.pair(a.code);
  assert.ok(a.valid(token));
  assert.equal(a.pair(a.code), null);
  now=900001;
  assert.ok(!a.valid(token));
  const b=pairing(()=>now);
  for(let i=0;i<5;i++) b.pair('bad');
  assert.equal(b.pair(b.code),null);
  const c=pairing(()=>now);
  now+=120001;
  assert.equal(c.pair(c.code),null);
});
test('backup round trip and tampering',()=>{
  const pass='test-passphrase', data=Buffer.from('test');
  const b=seal(data,pass);
  assert.deepEqual(unseal(b,pass),data);
  b[b.length-1]^=1;
  assert.throws(()=>unseal(b,pass));
});
test('URL and desktop endpoint restrictions',()=>{
  for(const u of ['file:///a','http://127.1','http://192.168.0.1','https://user:pass@example.org']) assert.throws(()=>publicLink(u));
  assert.throws(()=>client({url:'https://example.org',token:'test'}));
});
test('workflow validates before sending, deduplicates and defaults to review',async()=>{
  const calls=[];
  const api=client({url:'http://127.0.0.1:3001',token:'fake',fetcher:async (url,opts)=>{
    calls.push(JSON.parse(opts.body)); return Response.json({id:'id'});
  }});
  const good={url:'https://example.org/a'};
  await assert.rejects(workflow(api,{version:1,steps:[good,{url:'invalid'}]},true));
  await workflow(api,{version:1,steps:[good]});
  assert.equal(calls.length,0);
  await workflow(api,{version:1,steps:[good,good]},true);
  assert.deepEqual(calls,[{...good,start:false}]);
});

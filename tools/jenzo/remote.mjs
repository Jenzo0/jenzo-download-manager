// Explicitly started LAN bridge. One short-lived mobile session, no desktop credentials sent to it.
import { randomBytes, randomInt, timingSafeEqual } from 'node:crypto';
import { createServer } from 'node:https';
import { readFile } from 'node:fs/promises';
import { isIPv4 } from 'node:net';
import { publicLink } from './sdk.mjs';

const privateIP = ip => isIPv4(ip) && /^(10|192\.168|172\.(1[6-9]|2\d|3[01]))\./.test(ip);
function same(a,b) {
  const x = Buffer.from(a), y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x,y);
}
export function pairing(now = Date.now) {
  const code = randomInt(10000000,100000000).toString();
  const deadline = now() + 120000;
  let attempts = 0, session, end;
  return {
    code,
    pair(input) {
      if (session || now() >= deadline || ++attempts > 5 || !same(code,input)) return null;
      end = now() + 900000;
      session = randomBytes(32).toString('base64url');
      return session;
    },
    valid(token) { return !!session && now() < end && same(session,token); },
  };
}

export async function serve(api, ip, cert, key) {
  if (!privateIP(ip)) throw new Error('Select the private IPv4 of your LAN adapter');
  const origin = 'https://' + ip + ':8443';
  const auth = pairing();
  const page = await readFile(new URL('./remote.html',import.meta.url));
  const js = await readFile(new URL('./phone.js',import.meta.url));
  const server = createServer({cert:await readFile(cert),key:await readFile(key),minVersion:'TLSv1.2',requestTimeout:10000},async (req,res) => {
    res.setHeader('Cache-Control','no-store');
    res.setHeader('Content-Security-Policy',"default-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'");
    res.setHeader('X-Content-Type-Options','nosniff');
    const reply = (status,data) => res.writeHead(status,{'Content-Type':'application/json'}).end(JSON.stringify(data));
    try {
      if (!privateIP(req.socket.remoteAddress) || req.headers.host !== ip + ':8443') return reply(403,{});
      if (req.method === 'GET' && req.url === '/') return res.writeHead(200,{'Content-Type':'text/html; charset=utf-8'}).end(page);
      if (req.method === 'GET' && req.url === '/phone.js') return res.writeHead(200,{'Content-Type':'text/javascript'}).end(js);
      if (req.method !== 'POST' || req.headers.origin !== origin || req.headers['content-type'] !== 'application/json') return reply(403,{});
      let body = '';
      req.setEncoding('utf8');
      for await (const chunk of req) {
        body += chunk;
        if (body.length > 8192) return reply(413,{});
      }
      const data = JSON.parse(body);
      if (req.url === '/pair') {
        const session = auth.pair(String(data.code));
        return reply(session ? 200 : 403, {session});
      }
      if (!auth.valid(req.headers['x-session'] || '')) return reply(403,{});
      if (req.url === '/list') {
        const items = await api.list();
        return reply(200,items.slice(0,100).map(({fileName,status,downloaded,size}) => ({fileName,status,downloaded,size})));
      }
      if (req.url === '/add') {
        await api.add(publicLink(data.url), {start:false});
        return reply(200,{queued:true});
      }
      reply(404,{});
    } catch { reply(400,{}); }
  });
  server.on('error',e => {console.error(e.message);process.exitCode=1;});
  server.listen(8443,ip,()=>{
    console.log('Open',origin,'and enter',auth.code,'within two minutes. Ctrl+C disconnects.');
    setTimeout(()=>{ server.close(); server.closeAllConnections(); },17*60000).unref();
  });
}

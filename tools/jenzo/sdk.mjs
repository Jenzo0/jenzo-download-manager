// Node 22+. No background service, global hooks or third-party runtime dependencies.
export function publicLink(input) {
  const u = new URL(input);
  if (!['http:', 'https:'].includes(u.protocol) || u.username || u.password || !u.hostname ||
      u.hostname.includes(':') || !u.hostname.includes('.') || /(^|\.)(local|internal|localhost)$/.test(u.hostname) ||
      /^(0|10|127|169\.254|172\.(1[6-9]|2\d|3[01])|192\.168|100\.(6[4-9]|[7-9]\d|1[01]\d|12[0-7]))\./.test(u.hostname))
    throw new Error('Expected a public HTTP(S) address');
  return u.href;
}

export function client({ url = process.env.JENZO_API_URL, token = process.env.JENZO_API_TOKEN, fetcher = fetch } = {}) {
  if (!url || !token) throw new Error('Set JENZO_API_URL and JENZO_API_TOKEN');
  const base = new URL(url);
  if (base.hostname !== '127.0.0.1' || base.protocol !== 'http:' || base.username || base.password)
    throw new Error('Use the JDM loopback API on 127.0.0.1');
  async function call(path, data) {
    const r = await fetcher(base.origin + '/api/v1/' + path, {
      method: data ? 'POST' : 'GET', redirect: 'error', signal: AbortSignal.timeout(15000),
      headers: { Authorization: 'Bearer ' + token, 'Content-Type': 'application/json' },
      body: data && JSON.stringify(data),
    });
    if (!r.ok) throw new Error('JDM returned HTTP ' + r.status);
    return r.json();
  }
  return Object.freeze({
    list: () => call('downloads'),
    usage: () => call('usage'),
    add: (link, {queueId, checksum, start = false} = {}) =>
      call('downloads', {url: publicLink(link), queueId, checksum, start}),
  });
}

// Validate the whole file before adding anything. No shell commands, paths or executable plugins.
export async function workflow(api, config, apply = false) {
  if (config.version !== 1 || !Array.isArray(config.steps) || config.steps.length > 500)
    throw new Error('Invalid v1 workflow');
  const seen = new Set();
  const steps = config.steps.map(({url, queueId, checksum}) => {
    if (queueId != null && typeof queueId !== 'string') throw new Error('Invalid queue');
    if (checksum != null && !/^sha256:[a-f\d]{64}$/i.test(checksum)) throw new Error('Invalid SHA-256');
    return {url: publicLink(url), queueId, checksum};
  }).filter(({url}) => !seen.has(url) && seen.add(url));
  const ids = [];
  if (apply) for (const step of steps) ids.push((await api.add(step.url, step)).id);
  return {planned: steps.length, ids};
}

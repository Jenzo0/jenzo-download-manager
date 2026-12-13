// Real-app smoke test: unpacked extension + real jenzo-native-host + real Jenzo desktop
// binary against the local test site (extension/e2e/site.mjs) in an isolated temp
// JENZO_DATA_DIR and browser profile.
//
//   npm run e2e:real --prefix extension -- --app <path-to-jenzo> [--browser chromium|firefox]
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, statSync, writeFileSync } from 'node:fs';
import { createConnection, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from 'playwright';
import { startSite } from './site.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const extRoot = resolve(here, '..');
const repo = resolve(extRoot, '..');
const CHROME_ID = 'gkjhkpplhodplkeeefopddeaggdlcile';
const FIREFOX_ID = 'jenzo@jenzo.dev';

const USAGE = `Usage: node e2e/smoke-real-app.mjs [options]

Smoke-tests the REAL built/installed Jenzo desktop binary + jenzo-native-host +
unpacked extension against e2e/site.mjs in an isolated temp JENZO_DATA_DIR and
browser profile. Restores Windows NativeMessagingHosts registry keys on exit.

Options:
  --app <path>                Path to real Jenzo executable (or env JENZO_APP_PATH)
  --host <path>               Path to jenzo-native-host (or env JENZO_HOST_EXE)
  --browser chromium|firefox  Browser to smoke-test (default: chromium, or JENZO_E2E_BROWSER)
  --chrome-path <path>        Explicit Chromium / Chrome-for-Testing binary
  --firefox-path <path>       Explicit Mozilla Firefox binary
  --headed                    Run browser visibly instead of headless
  --keep-temp                 Preserve temp JENZO_DATA_DIR / profiles after run
  -h, --help                  Show this help and exit

Pre-release smoke matrix covered:
  1. Launch on first capture  (app down -> click download -> host spawns app --background)
  2. Normal queue handoff     (app up -> click second link -> accepted without relaunch)
  3. Zero duplicate download  (browser download dir stays empty on captured handoffs)
  4. Fail-open when host gone (unregister host -> browser completes download itself)

Note: Quit any already-running Jenzo desktop instance before running e2e:real
(single-instance enforcement prevents a second isolated app process from starting).
`;

function parseArgs(argv) {
  const opts = {
    app: process.env.JENZO_APP_PATH ?? null,
    host: process.env.JENZO_HOST_EXE ?? null,
    browser: (process.env.JENZO_E2E_BROWSER ?? 'chromium').toLowerCase(),
    chromePath: process.env.JENZO_E2E_CHROME_PATH ?? null,
    firefoxPath: process.env.JENZO_E2E_FIREFOX_PATH ?? null,
    headed: process.env.JENZO_E2E_HEADED === '1',
    keepTemp: false,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const raw = argv[i];
    const eq = raw.indexOf('=');
    const flag = eq >= 0 ? raw.slice(0, eq) : raw;
    const nextVal = () => {
      if (eq >= 0) return raw.slice(eq + 1);
      if (i + 1 >= argv.length) throw new Error(`Missing value for ${flag}`);
      i += 1;
      return argv[i];
    };
    switch (flag) {
      case '-h':
      case '--help':
        opts.help = true;
        break;
      case '--app':
        opts.app = nextVal();
        break;
      case '--host':
        opts.host = nextVal();
        break;
      case '--browser':
        opts.browser = nextVal().toLowerCase();
        break;
      case '--chrome-path':
        opts.chromePath = nextVal();
        break;
      case '--firefox-path':
        opts.firefoxPath = nextVal();
        break;
      case '--headed':
        opts.headed = true;
        break;
      case '--keep-temp':
        opts.keepTemp = true;
        break;
      default:
        throw new Error(`Unknown option: ${raw}`);
    }
  }
  if (!opts.help && opts.browser !== 'chromium' && opts.browser !== 'firefox') {
    throw new Error(`Unsupported --browser "${opts.browser}" (expected chromium or firefox)`);
  }
  return opts;
}

function candidateTargetRoots() {
  return [
    ...(process.env.CARGO_TARGET_DIR ? [resolve(repo, process.env.CARGO_TARGET_DIR)] : []),
    join(repo, 'target'),
    resolve(repo, '..', 'build', 'target'),
    resolve(repo, '..', '..', 'build', 'wt-targets', basename(repo)),
  ];
}

function resolveAppExe(explicit) {
  if (explicit) {
    const p = resolve(explicit);
    if (!existsSync(p)) throw new Error(`App executable not found: ${p}`);
    return p;
  }
  const names = process.platform === 'win32' ? ['jenzo.exe', 'jenzo'] : ['jenzo', 'jenzo.exe'];
  const candidates = [];
  for (const dir of candidateTargetRoots()) {
    for (const profile of ['release', 'debug']) {
      for (const name of names) candidates.push(join(dir, profile, name));
    }
  }
  if (process.platform === 'win32') {
    const portableRoot = resolve(repo, '..', '..', 'build', 'portable');
    if (existsSync(portableRoot)) {
      for (const entry of readdirSync(portableRoot)) {
        candidates.push(join(portableRoot, entry, 'jenzo.exe'));
      }
    }
    if (process.env.LOCALAPPDATA) candidates.push(join(process.env.LOCALAPPDATA, 'Jenzo', 'jenzo.exe'));
    if (process.env.ProgramFiles) candidates.push(join(process.env.ProgramFiles, 'Jenzo', 'jenzo.exe'));
  } else if (process.platform === 'darwin') {
    candidates.push('/Applications/Jenzo.app/Contents/MacOS/jenzo');
  } else {
    candidates.push('/usr/bin/jenzo', '/usr/local/bin/jenzo');
  }
  const found = candidates.find(existsSync);
  if (!found) {
    throw new Error('Real Jenzo binary not found. Pass --app <path-to-jenzo> (or set JENZO_APP_PATH). Run with --help for usage.');
  }
  return found;
}

function resolveHostExe(explicit, appExe) {
  if (explicit) {
    const p = resolve(explicit);
    if (!existsSync(p)) throw new Error(`Native host executable not found: ${p}`);
    return p;
  }
  const names = process.platform === 'win32'
    ? ['jenzo-native-host.exe', 'jenzo-native-host']
    : ['jenzo-native-host', 'jenzo-native-host.exe'];
  const candidates = [];
  for (const name of names) candidates.push(join(dirname(appExe), name));
  for (const dir of candidateTargetRoots()) {
    for (const profile of ['release', 'debug']) {
      for (const name of names) candidates.push(join(dir, profile, name));
    }
  }
  const found = candidates.find(existsSync);
  if (!found) {
    throw new Error('jenzo-native-host binary not found. Build it with `cargo build -p jenzo-native-host --release` or pass --host <path>.');
  }
  return found;
}

function resolveFirefoxExe(explicit) {
  if (explicit) {
    const p = resolve(explicit);
    if (!existsSync(p)) throw new Error(`Firefox executable not found: ${p}`);
    return p;
  }
  const candidates = [];
  if (process.platform === 'win32') {
    if (process.env.ProgramFiles) {
      candidates.push(
        join(process.env.ProgramFiles, 'Mozilla Firefox', 'firefox.exe'),
        join(process.env.ProgramFiles, 'Firefox Developer Edition', 'firefox.exe'),
      );
    }
    if (process.env['ProgramFiles(x86)']) {
      candidates.push(join(process.env['ProgramFiles(x86)'], 'Mozilla Firefox', 'firefox.exe'));
    }
    if (process.env.LOCALAPPDATA) {
      candidates.push(join(process.env.LOCALAPPDATA, 'Mozilla Firefox', 'firefox.exe'));
    }
  } else if (process.platform === 'darwin') {
    candidates.push('/Applications/Firefox.app/Contents/MacOS/firefox');
  } else {
    for (const name of ['firefox', 'firefox-esr']) {
      try {
        const out = execFileSync('which', [name], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
        if (out) candidates.push(out);
      } catch {
        /* not on PATH */
      }
    }
  }
  const found = candidates.find(existsSync);
  if (!found) {
    throw new Error('Mozilla Firefox executable not found. Pass --firefox-path <path> (or set JENZO_E2E_FIREFOX_PATH).');
  }
  return found;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(fn, timeoutMs = 10000, what = 'condition') {
  const end = Date.now() + timeoutMs;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(75);
  }
}

const REG_KEYS = {
  chrome: 'HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\dev.jenzo.host',
  chromium: 'HKCU\\Software\\Chromium\\NativeMessagingHosts\\dev.jenzo.host',
  edge: 'HKCU\\Software\\Microsoft\\Edge\\NativeMessagingHosts\\dev.jenzo.host',
  helium: 'HKCU\\Software\\imput\\Helium\\NativeMessagingHosts\\dev.jenzo.host',
  firefox: 'HKCU\\Software\\Mozilla\\NativeMessagingHosts\\dev.jenzo.host',
};
function regRead(key) {
  try {
    const out = execFileSync('reg', ['query', key, '/ve'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
    return /REG_SZ\s+(.*)/.exec(out)?.[1]?.trim() ?? null;
  } catch {
    return null;
  }
}
function regExists(key) {
  try {
    execFileSync('reg', ['query', key], { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
}
const parentOf = (key) => key.slice(0, key.lastIndexOf('\\'));
function regRestore(key, value) {
  if (value === null) {
    try {
      execFileSync('reg', ['delete', key, '/f'], { stdio: 'ignore' });
    } catch {
      /* absent */
    }
  } else {
    execFileSync('reg', ['add', key, '/ve', '/d', value, '/f'], { stdio: 'ignore' });
  }
}

function isPidAlive(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return false;
  try {
    process.kill(pid, 0);
    return true;
  } catch (e) {
    return e?.code === 'EPERM';
  }
}

async function terminateProcessTree(pid) {
  if (!Number.isInteger(pid) || pid <= 0) return;
  if (process.platform === 'win32') {
    try {
      execFileSync('taskkill', ['/PID', String(pid), '/T', '/F'], { stdio: 'ignore' });
    } catch {
      try {
        process.kill(pid);
      } catch {
        /* already exited */
      }
    }
  } else {
    try {
      process.kill(pid, 'SIGTERM');
    } catch {
      /* already exited */
    }
    const exited = await until(() => !isPidAlive(pid), 3000, 'process exit').then(() => true, () => false);
    if (!exited) {
      try {
        process.kill(pid, 'SIGKILL');
      } catch {
        /* already exited */
      }
    }
  }
  await until(() => !isPidAlive(pid), 4000, 'process exit').catch(() => {});
}

function readIpc(ipcFile) {
  if (!existsSync(ipcFile)) return null;
  try {
    const info = JSON.parse(readFileSync(ipcFile, 'utf8'));
    return info?.port && info?.token ? info : null;
  } catch {
    return null;
  }
}

async function checkAppHealth(ipc) {
  try {
    const res = await fetch(`http://127.0.0.1:${ipc.port}/v1/health`, {
      headers: { Authorization: `Bearer ${ipc.token}` },
      signal: AbortSignal.timeout(1500),
    });
    if (!res.ok) return null;
    return await res.json();
  } catch {
    return null;
  }
}

function freePort() {
  return new Promise((resolvePort, reject) => {
    const srv = createServer();
    srv.listen(0, '127.0.0.1', () => {
      const port = srv.address().port;
      srv.close(() => resolvePort(port));
    });
    srv.on('error', reject);
  });
}

// Minimal Firefox Remote Debugging Protocol (RDP) client for loading an unpacked
// temporary add-on and driving clicks in an isolated Firefox profile.
class FirefoxRdp {
  constructor(socket) {
    this.socket = socket;
    this.buf = Buffer.alloc(0);
    this.queue = [];
    this.waiters = [];
    socket.on('data', (chunk) => {
      this.buf = Buffer.concat([this.buf, chunk]);
      this.drain();
    });
    socket.on('error', (err) => {
      while (this.waiters.length) this.waiters.shift().reject(err);
    });
    socket.on('close', () => {
      while (this.waiters.length) this.waiters.shift().reject(new Error('Firefox RDP socket closed'));
    });
  }

  static async connect(port, timeoutMs = 12000) {
    const end = Date.now() + timeoutMs;
    for (;;) {
      try {
        const socket = await new Promise((res, rej) => {
          const s = createConnection({ host: '127.0.0.1', port }, () => res(s));
          s.once('error', rej);
        });
        const client = new FirefoxRdp(socket);
        await client.nextFrom('root', 5000); // initial greeting
        return client;
      } catch {
        if (Date.now() > end) throw new Error(`timed out connecting to Firefox RDP on 127.0.0.1:${port}`);
        await sleep(150);
      }
    }
  }

  drain() {
    for (;;) {
      const colon = this.buf.indexOf(0x3a); // ':'
      if (colon < 0) return;
      const len = Number(this.buf.subarray(0, colon).toString('ascii'));
      if (!Number.isInteger(len) || len < 0) throw new Error('Invalid Firefox RDP frame length');
      const total = colon + 1 + len;
      if (this.buf.length < total) return;
      const msg = JSON.parse(this.buf.subarray(colon + 1, total).toString('utf8'));
      this.buf = this.buf.subarray(total);
      const idx = this.waiters.findIndex((w) => w.pred(msg));
      if (idx >= 0) {
        const [w] = this.waiters.splice(idx, 1);
        clearTimeout(w.timer);
        w.resolve(msg);
      } else {
        this.queue.push(msg);
      }
    }
  }

  nextWhere(pred, timeoutMs = 8000) {
    const hit = this.queue.findIndex(pred);
    if (hit >= 0) return Promise.resolve(this.queue.splice(hit, 1)[0]);
    return new Promise((resolveMsg, reject) => {
      const w = {
        pred,
        resolve: resolveMsg,
        reject,
        timer: setTimeout(() => {
          const idx = this.waiters.indexOf(w);
          if (idx >= 0) this.waiters.splice(idx, 1);
          reject(new Error('timed out waiting for Firefox RDP reply'));
        }, timeoutMs),
      };
      this.waiters.push(w);
    });
  }

  nextFrom(from, timeoutMs = 8000) {
    return this.nextWhere((m) => m.from === from && !m.type?.endsWith('Event') && m.type !== 'consoleAPICall', timeoutMs);
  }

  async request(to, type, extra = {}, timeoutMs = 8000) {
    const body = Buffer.from(JSON.stringify({ to, type, ...extra }), 'utf8');
    const frame = Buffer.concat([Buffer.from(`${body.length}:`, 'ascii'), body]);
    this.socket.write(frame);
    const reply = await this.nextFrom(to, timeoutMs);
    if (reply.error) throw new Error(`Firefox RDP ${type} failed: ${reply.error} ${reply.message ?? ''}`);
    return reply;
  }

  close() {
    this.socket.destroy();
  }
}

async function runChromiumSmoke({ opts, appExe, hostExe, extDir, tmp, dataDir, nmDir, site }) {
  const results = [];
  const step = async (name, fn) => {
    const t = Date.now();
    try {
      const info = await fn();
      results.push({ name, ok: true, ms: Date.now() - t, info });
      console.log(`  ✔ ${name}${info ? ` — ${info}` : ''}`);
    } catch (e) {
      results.push({ name, ok: false, ms: Date.now() - t, info: e.message });
      console.log(`  ✘ ${name}\n    ${e.stack ?? e}`);
    }
  };

  const reg = execFileSync(hostExe, ['register', '--browsers', 'chromium', '--manifest-dir', nmDir, '--extension-id-chrome', CHROME_ID], {
    encoding: 'utf8',
    env: { ...process.env, JENZO_DATA_DIR: dataDir },
  });
  const regStatus = JSON.parse(reg);
  assert.ok(regStatus.every((s) => s.registered && s.pointsToThisHost), `host registration failed: ${reg}`);

  const profile1 = join(tmp, 'chromium-profile-1');
  const dlDir1 = join(tmp, 'chromium-downloads-1');
  const ipcFile = join(dataDir, 'ipc.json');
  const launchChromium = (profileDir, downloadDir) =>
    chromium.launchPersistentContext(profileDir, {
      ...(opts.chromePath ? { executablePath: opts.chromePath } : { channel: 'chromium' }),
      headless: !opts.headed,
      acceptDownloads: true,
      downloadsPath: downloadDir,
      args: [`--disable-extensions-except=${extDir}`, `--load-extension=${extDir}`],
      env: { ...process.env, JENZO_DATA_DIR: dataDir, JENZO_APP_PATH: appExe, JENZO_HOST_DEBUG: '1' },
      viewport: { width: 1280, height: 900 },
    });

  let context1;
  let spawnedPid = 0;
  try {
    context1 = await launchChromium(profile1, dlDir1);
    const sw = context1.serviceWorkers()[0] ?? (await context1.waitForEvent('serviceworker', { timeout: 10000 }));
    const extId = new URL(sw.url()).host;
    assert.equal(extId, CHROME_ID);
    const page = await context1.newPage();
    const cdp = await context1.newCDPSession(page);
    await cdp.send('Browser.setDownloadBehavior', { behavior: 'default' });
    await page.goto(`${site.origin}/`);

    await step('(1) launch on first capture + zero duplicate download (real app)', async () => {
      await until(() => sw.evaluate(() => globalThis.__jenzo.getConnection().state === 'app_down'), 20000, 'app_down before launch');
      assert.equal(existsSync(ipcFile), false, 'ipc.json must not exist before first capture');
      await page.click('#zip');
      const ipc = await until(
        () => readIpc(ipcFile),
        20000,
        'real app ipc.json after auto-launch (quit any existing Jenzo desktop instance if already running)',
      );
      spawnedPid = ipc.pid;
      const health = await until(() => checkAppHealth(ipc), 8000, 'real app /v1/health');
      assert.equal(health.ok, true);
      const lc = await until(
        () => sw.evaluate(() => {
          const c = globalThis.__jenzo.lastCapture;
          return c.result && c.result !== 'pending' ? { ...c } : null;
        }),
        15000,
        'first capture completion',
      );
      assert.equal(lc.result, 'handed off', `unexpected capture result: ${JSON.stringify(lc)}`);
      await until(() => sw.evaluate(() => globalThis.__jenzo.getConnection().state === 'connected'), 10000, 'connected state');
      await sleep(1200);
      const files = existsSync(dlDir1) ? readdirSync(dlDir1) : [];
      assert.equal(files.length, 0, `duplicate download left in browser dir: ${files}`);
      return `app pid=${spawnedPid}, v${health.version ?? ipc.version}, 0 files in dlDir`;
    });

    await step('(2) normal queue handoff while real app is running + zero duplicate download', async () => {
      const beforePid = readIpc(ipcFile)?.pid ?? spawnedPid;
      await sw.evaluate(() => {
        globalThis.__jenzo.lastCapture.url = undefined;
        globalThis.__jenzo.lastCapture.result = undefined;
      });
      await page.click('#sel-link');
      const lc = await until(
        () => sw.evaluate(() => {
          const c = globalThis.__jenzo.lastCapture;
          return c.url?.endsWith('/files/selected.7z') && c.result && c.result !== 'pending' ? { ...c } : null;
        }),
        8000,
        'second capture handoff',
      );
      assert.equal(lc.result, 'handed off', `unexpected handoff result: ${JSON.stringify(lc)}`);
      const afterPid = readIpc(ipcFile)?.pid ?? 0;
      assert.equal(afterPid, beforePid, 'running app pid changed unexpectedly');
      const popup = await context1.newPage();
      await popup.goto(`chrome-extension://${extId}/popup.html`);
      await popup.locator('#conn[data-state="connected"]').waitFor({ timeout: 4000 });
      await popup.close();
      await sleep(1200);
      const files = existsSync(dlDir1) ? readdirSync(dlDir1) : [];
      assert.equal(files.length, 0, `duplicate download left in browser dir: ${files}`);
      return `pid=${afterPid} (no relaunch), popup Connected, 0 files in dlDir`;
    });
  } finally {
    if (!spawnedPid) spawnedPid = readIpc(ipcFile)?.pid ?? 0;
    await terminateProcessTree(spawnedPid);
    await context1?.close().catch(() => {});
  }

  await step('(3) fail-open when native host is absent (browser completes download)', async () => {
    execFileSync(hostExe, ['unregister', '--browsers', 'chromium', '--manifest-dir', nmDir], {
      stdio: 'ignore',
      env: { ...process.env, JENZO_DATA_DIR: dataDir },
    });
    if (process.platform === 'win32') regRestore(REG_KEYS.chromium, null);

    const profile2 = join(tmp, 'chromium-profile-2');
    const dlDir2 = join(tmp, 'chromium-downloads-2');
    let context2;
    try {
      context2 = await launchChromium(profile2, dlDir2);
      const sw2 = context2.serviceWorkers()[0] ?? (await context2.waitForEvent('serviceworker', { timeout: 10000 }));
      const page2 = await context2.newPage();
      const cdp2 = await context2.newCDPSession(page2);
      await cdp2.send('Browser.setDownloadBehavior', { behavior: 'default' });
      await page2.goto(`${site.origin}/`);
      await page2.click('#zip');
      const lc = await until(
        () => sw2.evaluate(() => {
          const c = globalThis.__jenzo.lastCapture;
          return c.result && c.result !== 'pending' ? { ...c } : null;
        }),
        15000,
        'fail-open result without host',
      );
      assert.match(lc.result, /^fail-open: (host_missing|host_forbidden|disconnected)/);
      const files = await until(() => {
        if (!existsSync(dlDir2)) return null;
        const list = readdirSync(dlDir2);
        return list.includes('test.zip') && !list.some((f) => f.endsWith('.crdownload')) ? list : null;
      }, 10000, 'browser download completion on fail-open');
      assert.ok(statSync(join(dlDir2, 'test.zip')).size === 2 * 1024 * 1024, 'downloaded zip size mismatch');
      return `${lc.result}; browser downloaded ${files.join(',')}`;
    } finally {
      await context2?.close().catch(() => {});
    }
  });

  return results;
}

function writeFirefoxUserJs(profileDir, downloadDir) {
  mkdirSync(profileDir, { recursive: true });
  mkdirSync(downloadDir, { recursive: true });
  const prefs = [
    ['devtools.debugger.remote-enabled', true],
    ['devtools.debugger.prompt-connection', false],
    ['devtools.chrome.enabled', true],
    ['browser.download.folderList', 2],
    ['browser.download.dir', downloadDir],
    ['browser.download.useDownloadDir', true],
    ['browser.download.manager.showWhenStarting', false],
    ['browser.shell.checkDefaultBrowser', false],
    ['browser.startup.homepage_override.mstone', 'ignore'],
    ['datareporting.policy.dataSubmissionEnabled', false],
    ['toolkit.telemetry.enabled', false],
    ['xpinstall.signatures.required', false],
  ];
  writeFileSync(
    join(profileDir, 'user.js'),
    prefs.map(([k, v]) => `user_pref(${JSON.stringify(k)}, ${JSON.stringify(v)});`).join('\n') + '\n',
  );
}

async function launchFirefoxWithAddon({ firefoxExe, profileDir, downloadDir, url, extDir, env }) {
  writeFirefoxUserJs(profileDir, downloadDir);
  const rdpPort = await freePort();
  const args = [
    ...(env.JENZO_E2E_HEADED === '1' ? [] : ['-headless']),
    '-no-remote',
    '-profile',
    profileDir,
    '-start-debugger-server',
    String(rdpPort),
    url,
  ];
  const proc = spawn(firefoxExe, args, { env, stdio: 'ignore' });
  const rdp = await FirefoxRdp.connect(rdpPort, 15000);
  const root = await rdp.request('root', 'getRoot');
  assert.ok(root.addonsActor, 'Firefox RDP did not expose addonsActor');
  const installed = await rdp.request(root.addonsActor, 'installTemporaryAddon', { addonPath: extDir, openDevTools: false });
  assert.equal(installed.addon?.id, FIREFOX_ID, `unexpected Firefox addon id: ${JSON.stringify(installed)}`);

  const tab = await until(async () => {
    const list = await rdp.request('root', 'listTabs');
    return (list.tabs ?? []).find((t) => String(t.url ?? '').startsWith(url));
  }, 10000, 'Firefox test page tab');
  await rdp.request(tab.actor, 'attach').catch(() => {});
  const evalInPage = async (text) => {
    const reply = await rdp.request(tab.consoleActor, 'evaluateJSAsync', { text });
    if (reply.resultID) {
      const done = await rdp.nextWhere((m) => m.from === tab.consoleActor && m.resultID === reply.resultID, 5000);
      if (done.exception) throw new Error(`page eval failed: ${JSON.stringify(done.exception)}`);
      return done.result;
    }
    return reply.result;
  };
  const close = async () => {
    rdp.close();
    if (proc.pid) await terminateProcessTree(proc.pid);
  };
  return { evalInPage, close };
}

async function runFirefoxSmoke({ opts, appExe, hostExe, extDir, tmp, dataDir, nmDir, site }) {
  const firefoxExe = resolveFirefoxExe(opts.firefoxPath);
  const manifest = JSON.parse(readFileSync(join(extDir, 'manifest.json'), 'utf8'));
  assert.equal(manifest.browser_specific_settings?.gecko?.id, FIREFOX_ID);

  const results = [];
  const step = async (name, fn) => {
    const t = Date.now();
    try {
      const info = await fn();
      results.push({ name, ok: true, ms: Date.now() - t, info });
      console.log(`  ✔ ${name}${info ? ` — ${info}` : ''}`);
    } catch (e) {
      results.push({ name, ok: false, ms: Date.now() - t, info: e.message });
      console.log(`  ✘ ${name}\n    ${e.stack ?? e}`);
    }
  };

  const reg = execFileSync(hostExe, ['register', '--browsers', 'firefox', '--manifest-dir', nmDir, '--extension-id-firefox', FIREFOX_ID], {
    encoding: 'utf8',
    env: { ...process.env, JENZO_DATA_DIR: dataDir },
  });
  const regStatus = JSON.parse(reg);
  assert.ok(regStatus.every((s) => s.registered && s.pointsToThisHost), `Firefox host registration failed: ${reg}`);

  const ipcFile = join(dataDir, 'ipc.json');
  const dlDir1 = join(tmp, 'firefox-downloads-1');
  const profile1 = join(tmp, 'firefox-profile-1');
  const env1 = {
    ...process.env,
    JENZO_DATA_DIR: dataDir,
    JENZO_APP_PATH: appExe,
    JENZO_HOST_DEBUG: '1',
    ...(opts.headed ? { JENZO_E2E_HEADED: '1' } : {}),
  };

  let ff1;
  let spawnedPid = 0;
  try {
    ff1 = await launchFirefoxWithAddon({
      firefoxExe,
      profileDir: profile1,
      downloadDir: dlDir1,
      url: `${site.origin}/`,
      extDir,
      env: env1,
    });

    await step('(1) Firefox launch on first capture + zero duplicate download (real app)', async () => {
      await sleep(1000);
      assert.equal(existsSync(ipcFile), false, 'ipc.json must not exist before first capture');
      await ff1.evalInPage('document.getElementById("zip").click()');
      const ipc = await until(
        () => readIpc(ipcFile),
        20000,
        'real app ipc.json after Firefox auto-launch (quit any existing Jenzo desktop instance if already running)',
      );
      spawnedPid = ipc.pid;
      const health = await until(() => checkAppHealth(ipc), 8000, 'real app /v1/health');
      assert.equal(health.ok, true);
      await sleep(1500);
      const files = existsSync(dlDir1) ? readdirSync(dlDir1) : [];
      assert.equal(files.length, 0, `duplicate Firefox download left in dir: ${files}`);
      return `app pid=${spawnedPid}, v${health.version ?? ipc.version}, 0 files in dlDir`;
    });

    await step('(2) Firefox normal queue handoff while real app is running + zero duplicate download', async () => {
      const beforePid = readIpc(ipcFile)?.pid ?? spawnedPid;
      await ff1.evalInPage('document.getElementById("sel-link").click()');
      await sleep(1500);
      const afterPid = readIpc(ipcFile)?.pid ?? 0;
      assert.equal(afterPid, beforePid, 'running app pid changed unexpectedly');
      const files = existsSync(dlDir1) ? readdirSync(dlDir1) : [];
      assert.equal(files.length, 0, `duplicate Firefox download left in dir: ${files}`);
      return `pid=${afterPid} (no relaunch), 0 files in dlDir`;
    });
  } finally {
    if (!spawnedPid) spawnedPid = readIpc(ipcFile)?.pid ?? 0;
    await terminateProcessTree(spawnedPid);
    await ff1?.close().catch(() => {});
  }

  await step('(3) Firefox fail-open when native host is absent (browser completes download)', async () => {
    execFileSync(hostExe, ['unregister', '--browsers', 'firefox', '--manifest-dir', nmDir], {
      stdio: 'ignore',
      env: { ...process.env, JENZO_DATA_DIR: dataDir },
    });
    if (process.platform === 'win32') regRestore(REG_KEYS.firefox, null);

    const dlDir2 = join(tmp, 'firefox-downloads-2');
    const profile2 = join(tmp, 'firefox-profile-2');
    let ff2;
    try {
      ff2 = await launchFirefoxWithAddon({
        firefoxExe,
        profileDir: profile2,
        downloadDir: dlDir2,
        url: `${site.origin}/`,
        extDir,
        env: env1,
      });
      await sleep(800);
      await ff2.evalInPage('document.getElementById("zip").click()');
      const files = await until(() => {
        if (!existsSync(dlDir2)) return null;
        const list = readdirSync(dlDir2);
        return list.includes('test.zip') && !list.some((f) => f.endsWith('.part')) ? list : null;
      }, 12000, 'Firefox download completion on fail-open');
      assert.ok(statSync(join(dlDir2, 'test.zip')).size === 2 * 1024 * 1024, 'Firefox downloaded zip size mismatch');
      return `browser downloaded ${files.join(',')}`;
    } finally {
      await ff2?.close().catch(() => {});
    }
  });

  return results;
}

let opts;
try {
  opts = parseArgs(process.argv.slice(2));
} catch (e) {
  console.error(`error: ${e.message}\n\n${USAGE}`);
  process.exit(2);
}
if (opts.help) {
  console.log(USAGE);
  process.exit(0);
}

const extDir = resolve(extRoot, 'build', opts.browser);
if (!existsSync(join(extDir, 'manifest.json'))) {
  console.error(`error: Built ${opts.browser} extension not found at ${extDir}. Run: npm run build --prefix extension`);
  process.exit(1);
}

let appExe;
let hostExe;
try {
  appExe = resolveAppExe(opts.app);
  hostExe = resolveHostExe(opts.host, appExe);
} catch (e) {
  console.error(`error: ${e.message}`);
  process.exit(1);
}
const tmp = mkdtempSync(join(tmpdir(), 'jenzo-real-smoke-'));
const dataDir = join(tmp, 'data');
const nmDir = join(tmp, 'nm');
mkdirSync(dataDir, { recursive: true });

const backups = {};
const parentExisted = {};
if (process.platform === 'win32') {
  for (const [k, regKey] of Object.entries(REG_KEYS)) {
    backups[k] = regRead(regKey);
    parentExisted[k] = regExists(parentOf(regKey));
  }
}

console.log(`Jenzo real-app smoke (${opts.browser})\n  app:       ${appExe}\n  host:      ${hostExe}\n  extension: ${extDir}\n  dataDir:   ${dataDir}`);

let site;
let results = [];
try {
  site = await startSite();
  results = opts.browser === 'firefox'
    ? await runFirefoxSmoke({ opts, appExe, hostExe, extDir, tmp, dataDir, nmDir, site })
    : await runChromiumSmoke({ opts, appExe, hostExe, extDir, tmp, dataDir, nmDir, site });
} finally {
  await site?.close().catch(() => {});
  try {
    execFileSync(hostExe, ['unregister', '--manifest-dir', nmDir], {
      stdio: 'ignore',
      env: { ...process.env, JENZO_DATA_DIR: dataDir },
    });
  } catch {
    /* ignore */
  }
  if (process.platform === 'win32') {
    for (const [k, val] of Object.entries(backups)) regRestore(REG_KEYS[k], val);
    for (const [k, existed] of Object.entries(parentExisted)) {
      const parent = parentOf(REG_KEYS[k]);
      if (!existed && regExists(parent)) {
        const out = execFileSync('reg', ['query', parent], { encoding: 'utf8' });
        if (!out.toLowerCase().includes(`${parent.toLowerCase().replace('hkcu', 'hkey_current_user')}\\`)) {
          regRestore(parent, null);
        }
      }
    }
  }
  const hostLog = join(dataDir, 'logs', 'native-host.log');
  if (existsSync(hostLog)) {
    const lines = readFileSync(hostLog, 'utf8').trim().split('\n');
    console.log(`  host log (${lines.length} lines, last 5):\n    ${lines.slice(-5).join('\n    ')}`);
  }
  if (opts.keepTemp) {
    console.log(`  kept temp dir: ${tmp}`);
  } else {
    rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  }
}

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} real-app smoke checks passed (${opts.browser}).`);
process.exit(failed.length ? 1 : 0);

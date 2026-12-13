import { beforeAll, describe, expect, it } from 'vitest';
import { DEFAULT_SETTINGS } from '../src/shared/settings';

// No @types/node in extension/tsconfig.json; use process.getBuiltinModule just like video-sites.test.ts.
interface NodeFs {
  existsSync(path: URL): boolean;
  readdirSync(path: URL): string[];
  readFileSync(path: URL, encoding: 'utf8'): string;
  statSync(path: URL): { size: number };
}
interface NodeChildProcess {
  execFileSync(file: string, args: string[], opts: { cwd: URL; stdio: 'inherit' }): void;
}
declare const process: {
  execPath: string;
  getBuiltinModule(id: 'node:fs'): NodeFs;
  getBuiltinModule(id: 'node:child_process'): NodeChildProcess;
};

const fs = process.getBuiltinModule('node:fs');
const cp = process.getBuiltinModule('node:child_process');
const extRoot = new URL('../', import.meta.url);
const buildRoot = new URL('../build/', import.meta.url);

interface BuiltManifest {
  manifest_version: number;
  host_permissions?: string[];
  permissions?: string[];
  content_scripts?: Array<{ matches?: string[]; js?: string[] }>;
  browser_specific_settings?: {
    gecko?: {
      id?: string;
      data_collection_permissions?: { required?: string[] };
    };
  };
}

function readJson<T>(url: URL): T {
  return JSON.parse(fs.readFileSync(url, 'utf8')) as T;
}

describe('extension privacy invariants', () => {
  beforeAll(() => {
    const missing =
      !fs.existsSync(new URL('chromium/manifest.json', buildRoot)) ||
      !fs.existsSync(new URL('firefox/manifest.json', buildRoot));
    if (missing) {
      cp.execFileSync(process.execPath, ['build.mjs'], { cwd: extRoot, stdio: 'inherit' });
    }
  });

  it('keeps Chromium manifest permissions exact with <all_urls> only for download/video capture', () => {
    const manifest = readJson<BuiltManifest>(new URL('chromium/manifest.json', buildRoot));
    expect(manifest.manifest_version).toBe(3);
    expect(manifest.host_permissions).toEqual(['<all_urls>']);
    expect(manifest.content_scripts).toHaveLength(1);
    expect(manifest.content_scripts?.[0]?.matches).toEqual(['<all_urls>']);
    expect(manifest.permissions).toEqual([
      'downloads',
      'nativeMessaging',
      'cookies',
      'storage',
      'contextMenus',
      'scripting',
      'webRequest',
      'webNavigation',
      'alarms',
    ]);
  });

  it('declares Firefox data_collection_permissions.required === ["none"] and exact permissions', () => {
    const manifest = readJson<BuiltManifest>(new URL('firefox/manifest.json', buildRoot));
    expect(manifest.manifest_version).toBe(3);
    expect(manifest.host_permissions).toEqual(['<all_urls>']);
    expect(manifest.content_scripts).toHaveLength(1);
    expect(manifest.content_scripts?.[0]?.matches).toEqual(['<all_urls>']);
    expect(manifest.permissions).toEqual([
      'downloads',
      'nativeMessaging',
      'cookies',
      'storage',
      'contextMenus',
      'scripting',
      'webRequest',
      'webNavigation',
      'alarms',
      'webRequestBlocking',
    ]);
    expect(manifest.browser_specific_settings?.gecko?.id).toBe('jenzo@jenzo.dev');
    expect(manifest.browser_specific_settings?.gecko?.data_collection_permissions).toEqual({
      required: ['none'],
    });
  });

  it('ships zero hardcoded external URLs, telemetry SDKs, or network beacon APIs in built JS bundles', () => {
    const forbiddenUrls: string[] = [];
    const forbiddenApis: string[] = [];
    const urlPattern = /https?:\/\/[^\s"'`)<>]+/g;
    const telemetryPattern =
      /(?:google-analytics|googletagmanager|mixpanel|amplitude|segment\.io|sentry\.io|posthog|plausible\.io)/i;
    const networkApiPattern = /\b(?:XMLHttpRequest|WebSocket)\b|\bnavigator\s*\.\s*sendBeacon\b|(?:^|[^a-zA-Z0-9_$.])fetch\s*\(/;

    for (const target of ['chromium', 'firefox']) {
      const dir = new URL(`${target}/`, buildRoot);
      for (const file of fs.readdirSync(dir)) {
        const fileUrl = new URL(file, dir);
        if (file.endsWith('.js')) {
          const content = fs.readFileSync(fileUrl, 'utf8');
          const matches = content.match(urlPattern) ?? [];
          for (const url of matches) forbiddenUrls.push(`${target}/${file}: ${url}`);
          if (telemetryPattern.test(content) || networkApiPattern.test(content)) {
            forbiddenApis.push(`${target}/${file}`);
          }
        } else if (file.endsWith('.html')) {
          const content = fs.readFileSync(fileUrl, 'utf8');
          const matches = content.match(urlPattern) ?? [];
          for (const url of matches) {
            if (url !== 'https://example.com/path/*') {
              forbiddenUrls.push(`${target}/${file}: ${url}`);
            }
          }
        }
      }
      expect(fs.statSync(new URL(`jenzo-${target}.zip`, buildRoot)).size).toBeGreaterThan(0);
    }

    expect(forbiddenUrls).toEqual([]);
    expect(forbiddenApis).toEqual([]);
  });

  it('defaults to local-only extension state with cookie privacy controls available', () => {
    expect(DEFAULT_SETTINGS.cookieTransferMode).toBe('all');
    expect(DEFAULT_SETTINGS.cookieAllowedDomains).toEqual([]);
  });
});

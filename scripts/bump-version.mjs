#!/usr/bin/env node
// Bumps the Jenzo Download Manager (JDM) version across ALL workspace manifests,
// website download pages, root docs, and prunes stale build outputs in one command.
// Usage:
//   node source/scripts/bump-version.mjs 1.0.3
//   node source/scripts/bump-version.mjs patch | minor | major

import { copyFileSync, existsSync, readdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const sourceDir = dirname(__dirname);
const rootDir = dirname(sourceDir);

const tauriConfPath = join(sourceDir, 'app', 'src-tauri', 'tauri.conf.json');
const current = JSON.parse(readFileSync(tauriConfPath, 'utf8')).version;

const arg = process.argv[2] || 'patch';
let next = arg;
if (['patch', 'minor', 'major'].includes(arg)) {
  const [maj, min, pat] = current.split('.').map(Number);
  if (arg === 'patch') next = `${maj}.${min}.${pat + 1}`;
  if (arg === 'minor') next = `${maj}.${min + 1}.0`;
  if (arg === 'major') next = `${maj + 1}.0.0`;
}

if (!/^\d+\.\d+\.\d+$/.test(next)) {
  console.error(`Invalid version "${next}". Expected X.Y.Z or patch|minor|major.`);
  process.exit(1);
}

const esc = (s) => s.replace(/\./g, '\\.');

// 1. source/Cargo.toml
const cargoPath = join(sourceDir, 'Cargo.toml');
writeFileSync(
  cargoPath,
  readFileSync(cargoPath, 'utf8').replace(/^version\s*=\s*"[^"]+"/m, `version = "${next}"`)
);

// 2. source/app/package.json, source/extension/package.json, source/app/src-tauri/tauri.conf.json
for (const pkgRel of [['app', 'package.json'], ['extension', 'package.json'], ['app', 'src-tauri', 'tauri.conf.json']]) {
  const p = join(sourceDir, ...pkgRel);
  const json = JSON.parse(readFileSync(p, 'utf8'));
  json.version = next;
  writeFileSync(p, JSON.stringify(json, null, 2) + '\n');
}

// 3. Website pages + site.js
function walkFiles(dir, exts) {
  const out = [];
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir)) {
    const full = join(dir, name);
    const st = statSync(full);
    if (st.isDirectory()) out.push(...walkFiles(full, exts));
    else if (exts.some((e) => name.endsWith(e))) out.push(full);
  }
  return out;
}

const siteFiles = walkFiles(join(sourceDir, 'site'), ['.html', '.js']);
for (const file of siteFiles) {
  const orig = readFileSync(file, 'utf8');
  const updated = orig
    .replace(new RegExp(`(\\?v=)${esc(current)}`, 'g'), `$1${next}`)
    .replace(new RegExp(`("softwareVersion":\\s*")${esc(current)}(")`, 'g'), `$1${next}$2`)
    .replace(new RegExp(`(releases/(?:tag|download)/v)${esc(current)}`, 'g'), `$1${next}`)
    .replace(new RegExp(`(Jenzo(?:\\.Download\\.Manager)?[_-])${esc(current)}`, 'g'), `$1${next}`);
  if (updated !== orig) writeFileSync(file, updated);
}

// 4. source/README.md + mirror to root README.md and CHANGELOG.md
const srcReadme = join(sourceDir, 'README.md');
if (existsSync(srcReadme)) {
  const orig = readFileSync(srcReadme, 'utf8');
  const updated = orig
    .replace(new RegExp(`v${esc(current)}`, 'g'), `v${next}`)
    .replace(new RegExp(`Version ${esc(current)}`, 'g'), `Version ${next}`)
    .replace(new RegExp(`(Jenzo(?:\\.Download\\.Manager)?[_-])${esc(current)}`, 'g'), `$1${next}`);
  if (updated !== orig) writeFileSync(srcReadme, updated);
  copyFileSync(srcReadme, join(rootDir, 'README.md'));
}
const srcChangelog = join(sourceDir, 'CHANGELOG.md');
if (existsSync(srcChangelog)) {
  copyFileSync(srcChangelog, join(rootDir, 'CHANGELOG.md'));
}

// 5. PROJECT_HANDOFF.md
const handoffPath = join(rootDir, 'PROJECT_HANDOFF.md');
if (existsSync(handoffPath)) {
  writeFileSync(
    handoffPath,
    readFileSync(handoffPath, 'utf8')
      .replace(/\*\*Current Version:\*\*\s*`[^`]+`/g, `**Current Version:** \`${next}\``)
      .replace(/\|\s*\*\*Current Version\*\*\s*\|\s*`[^`]+`/g, `| **Current Version** | \`${next}\``)
  );
}

console.log(`Bumped Jenzo Download Manager (JDM) version: ${current} -> ${next}`);
console.log('Next step: run build.bat all to rebuild clean installers, portable, and extensions for v' + next);

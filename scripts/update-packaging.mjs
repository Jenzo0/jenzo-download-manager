#!/usr/bin/env node
// Synchronizes version and SHA-256 digests from a published GitHub Release's SHA256SUMS.txt
// into packaging/winget, packaging/scoop, packaging/homebrew, and packaging/aur/PKGBUILD.
//
// Usage:
//   node scripts/update-packaging.mjs --version 1.0.1 --sums path/to/SHA256SUMS.txt
//   node scripts/update-packaging.mjs --tag v1.0.1   # downloads SHA256SUMS.txt via GitHub CLI

import { execFileSync } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const flag = (name) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
};

let version = flag("--version");
const tag = flag("--tag");
const sumsPath = flag("--sums");

if (!version && tag) version = tag.replace(/^v/, "");
if (!version) {
  version = JSON.parse(readFileSync(join(root, "app/src-tauri/tauri.conf.json"), "utf8")).version;
}
if (!/^\d+\.\d+\.\d+$/.test(version)) {
  console.error(`Invalid version "${version}". Expected X.Y.Z.`);
  process.exit(1);
}

let sumsText = "";
if (sumsPath) {
  sumsText = readFileSync(sumsPath, "utf8");
} else if (tag) {
  sumsText = execFileSync(
    "gh",
    [
      "release",
      "download",
      tag,
      "--repo",
      "Jenzo0/jenzo-download-manager",
      "--pattern",
      "SHA256SUMS.txt",
      "--output",
      "-",
    ],
    { encoding: "utf8" }
  );
} else {
  console.error("Pass either --sums <SHA256SUMS.txt> or --tag vX.Y.Z.");
  process.exit(1);
}

const hashes = new Map();
for (const line of sumsText.split(/\r?\n/)) {
  const m = /^\s*([a-fA-F0-9]{64})\s+\*?(.+?)\s*$/.exec(line);
  if (m) hashes.set(m[2], m[1].toLowerCase());
}

const requireHash = (file) => {
  const h = hashes.get(file);
  if (!h) {
    console.warn(`WARNING: missing SHA-256 for ${file} in SHA256SUMS.txt`);
  }
  return h;
};

const winSetup = `Jenzo.Download.Manager_${version}_x64-setup.exe`;
const winPortable = `Jenzo-${version}-windows-x64-portable.zip`;
const macArm = `Jenzo.Download.Manager_${version}_aarch64.dmg`;
const macX64 = `Jenzo.Download.Manager_${version}_x64.dmg`;
const linuxDeb = `Jenzo.Download.Manager_${version}_amd64.deb`;

// 1. Winget manifests
const wingetDir = join(root, "packaging/winget");
for (const file of [
  "Jenzo.JenzoDownloadManager.yaml",
  "Jenzo.JenzoDownloadManager.locale.en-US.yaml",
  "Jenzo.JenzoDownloadManager.installer.yaml",
]) {
  const p = join(wingetDir, file);
  let text = readFileSync(p, "utf8")
    .replace(/^PackageVersion:\s*.+$/m, `PackageVersion: ${version}`)
    .replace(/releases\/tag\/v\d+\.\d+\.\d+/g, `releases/tag/v${version}`)
    .replace(
      /releases\/download\/v\d+\.\d+\.\d+\/Jenzo(?:\.Download\.Manager)?_\d+\.\d+\.\d+_x64-setup\.exe/g,
      `releases/download/v${version}/${winSetup}`
    );
  const h = requireHash(winSetup);
  if (file.endsWith(".installer.yaml") && h) {
    text = text
      .replace(/^    # TODO\(release\):.*\r?\n/m, "")
      .replace(/^    InstallerSha256:\s*.+$/m, `    InstallerSha256: ${h.toUpperCase()}`);
  }
  writeFileSync(p, text);
}

// 2. Scoop manifest
{
  const p = join(root, "packaging/scoop/jenzo.json");
  const json = JSON.parse(readFileSync(p, "utf8"));
  json.version = version;
  json.architecture["64bit"].url = `https://github.com/Jenzo0/jenzo-download-manager/releases/download/v${version}/${winPortable}`;
  const h = requireHash(winPortable);
  if (h) json.architecture["64bit"].hash = h;
  writeFileSync(p, JSON.stringify(json, null, 2) + "\n");
}

// 3. Homebrew Cask
{
  const p = join(root, "packaging/homebrew/jenzo-download-manager.rb");
  let text = readFileSync(p, "utf8").replace(/^  version "[^"]+"$/m, `  version "${version}"`);
  const armH = requireHash(macArm);
  const x64H = requireHash(macX64);
  if (armH && x64H) {
    text = text
      .replace(/^  # TODO\(release\):.*\r?\n/m, "")
      .replace(
        /^  sha256 arm:\s+"[^"]+",\r?\n\s+intel:\s+"[^"]+"/m,
        `  sha256 arm:   "${armH}",\n         intel: "${x64H}"`
      );
  }
  writeFileSync(p, text);
}

// 4. AUR PKGBUILD
{
  const p = join(root, "packaging/aur/PKGBUILD");
  let text = readFileSync(p, "utf8").replace(/^pkgver=.+$/m, `pkgver=${version}`);
  const debH = requireHash(linuxDeb);
  if (debH) {
    text = text
      .replace(/^# TODO\(release\):.*\r?\n/m, "")
      .replace(/^sha256sums=\('[^']+'\)$/m, `sha256sums=('${debH}')`);
  }
  writeFileSync(p, text);
}

console.log(`Updated packaging manifests for v${version} (${hashes.size} checksums loaded).`);

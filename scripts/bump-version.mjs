#!/usr/bin/env node
// Run from a checkout with "node scripts/bump-version.mjs minor" or pass X.Y.Z.
// Package-manager manifests must be synchronized with the *built* asset hashes.
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
const path = file => fileURLToPath(new URL('../' + file, import.meta.url));
const read = file => readFileSync(path(file),'utf8');
const current = JSON.parse(read('app/src-tauri/tauri.conf.json')).version;
const [a,b,c] = current.split('.').map(Number);
const arg = process.argv[2] || 'patch';
const choices = {patch:[a,b,c+1], minor:[a,b+1,0], major:[a+1,0,0]};
const next = Object.hasOwn(choices,arg) ? choices[arg].join('.') : arg;
if (!/^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(next)) throw new Error('Expected X.Y.Z, patch, minor or major');
const files = new Map();
function change(file,pattern,expected) {
  let count = 0;
  const updated = read(file).replace(pattern, (match,prefix,version) => {
    if (version !== current) throw new Error('Version mismatch in ' + file);
    count++;
    return prefix + next;
  });
  if (count !== expected) throw new Error('Unexpected version count in ' + file);
  files.set(file,updated);
}
change('Cargo.toml',/^(version = ")([\d.]+)/gm,1);
change('Cargo.lock',/^(name = "jenzo-[^"]+"\r?\nversion = ")([\d.]+)/gm,8);
for (const file of ['app/package.json','app/src-tauri/tauri.conf.json','extension/package.json']) {
  change(file,/^(  "version": ")([\d.]+)/gm,1);
}
for (const dir of ['app','extension']) {
  change(dir+'/package-lock.json',/^(  "version": "|    "": \{\r?\n      "name": "[^"]+",\r?\n      "version": ")([\d.]+)/gm,2);
}
for (const file of ['README.md','docs/RELEASE_NOTES.md']) files.set(file,read(file).replaceAll(current,next));
for (const [file,data] of files) writeFileSync(path(file), data);
console.log('JDM ' + current + ' → ' + next);

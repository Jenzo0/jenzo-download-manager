import { randomBytes, createCipheriv, createDecipheriv, scryptSync } from 'node:crypto';
import { readFile, writeFile, mkdir, stat } from 'node:fs/promises';
import { join } from 'node:path';

const header = Buffer.from('JDMvault1');
const max = 64 * 1024 * 1024;
function key(pass, salt) {
  if (!pass || pass.length < 12) throw new Error('Use a passphrase of at least 12 characters');
  return scryptSync(pass, salt, 32, {N: 65536, r: 8, p: 1, maxmem: 128 * 1024 ** 2});
}
export function seal(data, pass) {
  const salt = randomBytes(16), nonce = randomBytes(12);
  const cipher = createCipheriv('aes-256-gcm', key(pass, salt), nonce);
  cipher.setAAD(header);
  const body = Buffer.concat([cipher.update(data), cipher.final()]);
  return Buffer.concat([header, salt, nonce, cipher.getAuthTag(), body]);
}
export function unseal(file, pass) {
  const n = header.length;
  if (file.length < n + 44 || !file.subarray(0, n).equals(header)) throw new Error('Unknown backup format');
  const decipher = createDecipheriv('aes-256-gcm', key(pass, file.subarray(n, n+16)), file.subarray(n+16, n+28));
  decipher.setAAD(header);
  decipher.setAuthTag(file.subarray(n+28, n+44));
  return Buffer.concat([decipher.update(file.subarray(n+44)), decipher.final()]);
}
async function read(path, limit) {
  const info = await stat(path);
  if (!info.isFile() || info.size > limit) throw new Error('Invalid input or size limit exceeded');
  return readFile(path);
}
const create = (path, data) => writeFile(path, data, {flag:'wx', mode:0o600});
export async function backup(settings, list, path, pass) {
  const data = {settings:JSON.parse(await read(settings,max)), list:JSON.parse(await read(list,max))};
  if (!Array.isArray(data.list.items) || !data.settings.downloads) throw new Error('Expected exported settings and download list');
  const bytes = Buffer.from(JSON.stringify(data));
  if (bytes.length > max) throw new Error('Backup exceeds 64 MiB');
  await create(path, seal(bytes, pass));
}
export async function restore(path, directory, pass) {
  const data = JSON.parse(unseal(await read(path,max+64),pass));
  await mkdir(directory, {mode:0o700});
  for (const k of ['settings','list']) await create(join(directory,k+'.json'), JSON.stringify(data[k],null,2));
}

import { readFile } from 'node:fs/promises';
import { client, workflow } from './sdk.mjs';
import { backup, restore } from './vault.mjs';
import { serve } from './remote.mjs';

const [cmd, a, b, c] = process.argv.slice(2);
try {
  switch (cmd) {
    case 'backup':
      await backup(a,b,c,process.env.JENZO_BACKUP_PASSPHRASE);
      console.log('Encrypted backup saved.');
      break;
    case 'restore':
      await restore(a,b,process.env.JENZO_BACKUP_PASSPHRASE);
      console.log('Review settings.json and list.json, then import both from JDM.');
      break;
    case 'workflow':
      console.log(await workflow(b === '--apply' ? client() : null, JSON.parse(await readFile(a,'utf8')), b === '--apply'));
      break;
    case 'remote':
      await serve(client(),a,b,c);
      break;
    default: throw new Error('Use backup SETTINGS LIST OUTPUT | restore INPUT NEW_FOLDER | workflow FILE [--apply] | remote PRIVATE_IPV4 CERT KEY');
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}

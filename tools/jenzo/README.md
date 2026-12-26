# Optional companion tools

Use Node.js 22 or newer in this directory. Run the tests with `node --test tools.test.mjs`. These utilities run only when explicitly started. The desktop app does not start a LAN server.

## Encrypted exports

1. Export settings and the download list in JDM. Use a private folder. The exports exclude credentials and strip URL queries. Some links will need refreshing.
2. Supply a unique passphrase of at least 12 characters through `JENZO_BACKUP_PASSPHRASE` in this process environment. Do not save it in a shell script or commit it.
3. Run `node main.mjs backup settings.json list.json backup.jdm`. The envelope uses scrypt and AES-256-GCM. No existing output is overwritten.
4. Run `node main.mjs restore backup.jdm new-folder`. Review both output JSON files, then import them in JDM. Clear the passphrase environment variable and protect or remove the plaintext copies.

The combined limit is 64 MiB. Media, partial files, credentials, permissions, session tokens and live checkpoints are excluded. A forgotten passphrase cannot be recovered.

## Workflows and SDK

Enable the Local API and supply `JENZO_API_URL=http://127.0.0.1:PORT` and a scoped `JENZO_API_TOKEN` for the current process. The workflow requires downloads_write. This example schedules one link for manual review.

```json
{"version":1,"steps":[{"url":"https://example.org/download.zip"}]}
```

Preview with `node main.mjs workflow jobs.json`. Add the validated links with `node main.mjs workflow jobs.json --apply`. A step accepts a URL, optional queueId and SHA-256 checksum in sha256:HEX form. A running queue can start queued items. Duplicate URLs in one input are skipped. On a server error, earlier additions remain.

For a local integration, import `client` from `./sdk.mjs` and call `client().list()`, `client().usage()` or `client().add(url)`. The adapter is a Node client for the scoped API. It does not load third-party code into the app.

## Jenzo Remote and QR import

Use a trusted private LAN. Keep private-network downloads disabled in JDM. Create a dedicated token with read and downloads_write only. Supply the API environment variables above. Use a TLS certificate valid for the selected private IPv4 and trusted by your phone. Protect the private key. Do not bypass browser certificate warnings or forward the port.

```sh
node main.mjs remote 192.168.1.20 cert.pem key.pem
```

Open the printed HTTPS URL on the phone. Enter the one-use code within two minutes. Five incorrect attempts disable pairing. One session lasts 15 minutes. Ctrl+C ends access. The phone can see up to 100 file names, transfer sizes and statuses. It can submit HTTP(S) links for desktop review. It cannot delete files, read directories or access the desktop token through this interface. Supported mobile browsers with BarcodeDetector can read a local QR image. Review the decoded URL before sending it. Revoke the desktop token after use.

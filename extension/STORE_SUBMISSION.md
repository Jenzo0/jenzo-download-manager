# JDM Browser Extension — Store Submission & Review Guide

This guide covers building, auditing, and submitting the Jenzo Download Manager (**JDM**) Manifest V3 extension to the **Chrome Web Store**, **Microsoft Edge Add-ons**, and **Firefox Add-ons (AMO)**.

## 1. Fixed Extension Identities (Do Not Change)

| Store / Browser | Identifier | Native Messaging Host |
| :--- | :--- | :--- |
| **Chromium / Chrome / Edge / Brave** | `gkjhkpplhodplkeeefopddeaggdlcile` (derived from `keys/public-key.txt`) | `dev.jenzo.host` |
| **Firefox / Zen** | `jenzo@jenzo.dev` (`strict_min_version: 140.0`) | `dev.jenzo.host` |

## 2. Reproducible Store Build

```bash
cd source/extension
npm ci
npm run typecheck
npm test
npm run build
```

Generated reproducible archives (fixed DOS timestamps for deterministic hashes):
- `source/extension/build/jenzo-chromium.zip` (Note: remove the `"key"` field only if Chrome Web Store requires stripping it for an existing item whose private key is already bound to the listing; for first upload with our pinned ID, upload the matching private key or keep store-managed key after verification.)
- `source/extension/build/jenzo-firefox.zip`

## 3. Permission Justifications (Reviewer Disclosure)

Every permission in `build.mjs` is strictly required for core download hand-off functionality:

| Permission | Justification |
| :--- | :--- |
| `downloads` | Intercepts browser downloads (`onDeterminingFilename` on Chromium, `onCreated` on Firefox) and cancels them only after JDM confirms hand-off (fail-open if JDM is unreachable). |
| `nativeMessaging` | Talks exclusively to the locally installed `dev.jenzo.host` native messaging host (which forwards authenticated loopback requests to JDM). |
| `cookies` | Optional authenticated download hand-off for gated/signed-in files. Respects `SameSite=Strict` cross-site protections (`storeCookiesToAdd`) and user-configurable domain allowlist / opt-out policy (`cookieTransferMode`). Never sent to any remote server other than the original download host. |
| `storage` | Persists capture settings and pause state locally in `chrome.storage.local`. |
| `contextMenus` | Adds "Download with JDM" and "Download all links with JDM" context menu actions. |
| `scripting` | Collects page links/media on explicit user action for batch downloads. |
| `webRequest` (+ `webRequestBlocking` on Firefox) | Correlates original request headers/referrers/HLS/DASH manifests and handles `Content-Disposition: attachment` hand-off in Firefox. |
| `webNavigation` | Resets per-tab sniffed media lists cleanly on navigation. |
| `alarms` | Periodic lightweight native-host health ping so the popup badge stays accurate. |
| `<all_urls>` host permission | Downloads and media streams can originate from any user-visited website; JDM cannot predict user download hosts in advance. |

## 4. Privacy & Data Collection Disclosure

- **Zero remote telemetry, zero analytics, zero ads, zero remote code execution.**
- Firefox `manifest.json` explicitly declares `"data_collection_permissions": { "required": ["none"] }`.
- All communication stays strictly on the local machine (`Extension -> dev.jenzo.host stdio -> 127.0.0.1 JDM IPC with owner-only token + Origin/Host checks`).
- Users can disable cookie hand-off globally or restrict it to an explicit domain allowlist in **JDM Options → Cookie transfer privacy policy**.

## 5. Pre-Submission Checklist

- [ ] Version matches workspace release version in `source/extension/package.json`.
- [ ] `npm run typecheck`, `npm test`, and `npm run build` pass with zero errors.
- [ ] `npm audit --omit=dev --audit-level=high` reports 0 high/critical vulnerabilities.
- [ ] Tested unpacked load in Chrome/Edge and temporary add-on load in Firefox (`about:debugging`) against a live JDM desktop build.
- [ ] Screenshots (1280×800), privacy policy link (`SECURITY.md`), and permission justifications above attached to store listing.

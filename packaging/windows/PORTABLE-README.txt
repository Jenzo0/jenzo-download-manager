Jenzo Download Manager (JDM) — Portable Edition (by Jenzo)
==========================================================

1. Run jenzo.exe. All settings, history and tools are kept in the "data" folder
   next to it (because portable.txt exists), so the folder can live on a USB drive.
   Saved secrets (Hugging Face tokens, proxy passwords) are encrypted via Windows DPAPI
   in data\vault.dpapi, while per-download cookies stay strictly in RAM.
2. CLI & MCP: jdm.exe is included next to jenzo.exe. Enable Settings -> Advanced ->
   Local API & CLI and create a scoped token to control JDM from the terminal or MCP hosts.
3. Browser integration: Jenzo registers its native messaging host for the current
   Windows user on start. Then add the extension:
     Chrome / Edge / Brave / Opera / Vivaldi: from the Chrome Web Store (it updates
     by itself) - https://chromewebstore.google.com/detail/jenzo-download-manager/gkjhkpplhodplkeeefopddeaggdlcile
     Firefox: about:debugging -> This Firefox -> Load Temporary Add-on ->
     extension\firefox\manifest.json
4. Settings -> Browser integration shows the status and repairs it in one click.
   Settings -> Diagnostics Center shows real-time health (redacted, zero secrets).

Requires the Microsoft Edge WebView2 runtime (preinstalled on Windows 10/11).

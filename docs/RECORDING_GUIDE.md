# Hero Demo Recording Guide (15–20s Above-the-Fold Loop)

This guide defines the exact capture workflow for recording JDM's above-the-fold hero demo loop (`docs/screenshots/hero-demo.gif` or `.mp4`).

## Target Shot List (15–20 seconds total)
1. **0:00 – 0:04 · `JDM ↔ JTM` Morphing Switcher:** Start in **JDM** (Dark Obsidian or Liquid Glass theme), click the top-left morphing pill to switch cleanly into **JTM** (BitTorrent workspace with live trackers & per-file bars), then switch back to **JDM**.
2. **0:04 – 0:12 · 32-Connection Dynamic Work-Stealing Live Lanes:** Start a multi-connection download (e.g. a Debian ISO or local `jenzo-testserver` stream), open the bottom **Details / Segments** inspector, and show the color-coded 16–32 segment lanes splitting remaining ranges in real time alongside the 60-second SVG speed sparkline.
3. **0:12 – 0:18 · Remote `.ZIP` Archive Inspector:** Open **Add URL** with a remote `.zip` archive supporting HTTP byte ranges, expand the file tree preview without downloading the full archive, and select a single file to download.

## Capture Settings
- **Window size:** `1280 × 720` (clean 16:9 framing, 100% DPI scaling, no personal usernames/tokens visible).
- **Frame rate:** `30 fps` (keeps GIF under 4–6 MB while staying fluid).
- **Recorder:** OBS Studio (MKV/MP4 lossless capture) or ScreenToGif.

## Compress to a Crisp, Low-Size GIF (< 5 MB) with `ffmpeg`
```bash
# Two-pass Lanczos + custom 256-color palette (sharp UI text, tiny file size)
ffmpeg -i raw-capture.mp4 -vf "fps=24,scale=960:-1:flags=lanczos,palettegen=stats_mode=diff" -y palette.png
ffmpeg -i raw-capture.mp4 -i palette.png -lavfi "fps=24,scale=960:-1:flags=lanczos [x]; [x][1:v] paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" -y docs/screenshots/hero-demo.gif
```

Once generated, replace the preview image in the **Hero Demo** block near the top of `README.md` with `docs/screenshots/hero-demo.gif`.

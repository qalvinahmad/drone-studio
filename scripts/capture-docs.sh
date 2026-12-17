#!/usr/bin/env bash
# Regenerates the README screenshots and demo GIF in docs/images.
# Needs Chrome (Playwright drives it) and ffmpeg. The AI talks to a local mock
# of the Messages API, so no key is read and nothing is billed.
set -euo pipefail
cd "$(dirname "$0")/.."
out=docs/images

(cd ui && npm run build)
cargo build --release --no-default-features
(cd ui && npx playwright test -c playwright.docs.config.ts)

# The 16 s of playback (loading trimmed) -> 800 px, 10 fps GIF, one palette.
ffmpeg -loglevel error -y -ss "$(cat "$out/demo.start")" -t 15.5 -i "$out/demo.webm" \
  -vf "fps=10,scale=800:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" \
  "$out/demo.gif"
rm -rf "$out/demo.webm" "$out/demo.start" "$out/.video"
magick packaging/ikon.png -resize 160x160 -strip "$out/icon.png"
ls -lh "$out"

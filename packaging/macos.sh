#!/bin/sh
# Membangun Kawanan.app di folder dist/.
set -eu
cd "$(dirname "$0")/.."

(cd ui && { [ -d node_modules ] || npm ci; } && npm run build)
cargo build --release

app=dist/Kawanan.app
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$tmp/Kawanan.iconset"
cp target/release/kawanan "$app/Contents/MacOS/kawanan"
cp packaging/Info.plist "$app/Contents/Info.plist"

for s in 16 32 128 256 512; do
  sips -z $s $s packaging/ikon.png --out "$tmp/Kawanan.iconset/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d packaging/ikon.png --out "$tmp/Kawanan.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/Kawanan.iconset" -o "$app/Contents/Resources/Kawanan.icns"
codesign --force --sign - "$app"
echo "Selesai: $app"

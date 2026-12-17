#!/bin/sh
# Membangun "Drone Studio.app" di folder dist/.
set -eu
cd "$(dirname "$0")/.."

(cd ui && { [ -d node_modules ] || npm ci; } && npm run build)
cargo build --release

app="dist/Drone Studio.app"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$tmp/DroneStudio.iconset"
cp target/release/drone-studio "$app/Contents/MacOS/drone-studio"
cp packaging/Info.plist "$app/Contents/Info.plist"

for s in 16 32 128 256 512; do
  sips -z $s $s packaging/ikon.png --out "$tmp/DroneStudio.iconset/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z $d $d packaging/ikon.png --out "$tmp/DroneStudio.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/DroneStudio.iconset" -o "$app/Contents/Resources/DroneStudio.icns"
codesign --force --sign - "$app"
echo "Selesai: $app"

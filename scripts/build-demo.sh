#!/bin/sh
# Builds the read-only web demo into ui/dist-demo: the Viewer as static files,
# with the demo show written by the real server. Deploy that folder to any
# static host (Vercel, Netlify, GitHub Pages).
set -eu
cd "$(dirname "$0")/.."
out=ui/dist-demo
cargo build --release --no-default-features
(cd ui && npx tsc --noEmit && VITE_STATIC=1 npx vite build --base ./ --outDir dist-demo --emptyOutDir)

data=$(mktemp -d)
port=${DEMO_PORT:-7831}
./target/release/drone-studio --headless --port "$port" --data "$data" >/dev/null 2>&1 &
pid=$!
trap 'kill $pid 2>/dev/null; rm -rf "$data"' EXIT
url="http://127.0.0.1:$port/api"
i=0
until curl -sf "$url/me" >/dev/null; do
  i=$((i + 1)); [ $i -lt 100 ] || { echo "server did not start" >&2; exit 1; }
  sleep 0.2
done
curl -sf -X POST "$url/projects/nusantara" >/dev/null
mkdir -p "$out/data"
printf '{"operator":false}' > "$out/data/me.json"
curl -sf "$url/show" > "$out/data/show.json"
rev=$(sed -n 's/.*"revision":\([0-9]*\).*/\1/p' "$out/data/show.json")
curl -sf "$url/show/$rev/data" > "$out/data/show.bin"
cat > "$out/vercel.json" <<'JSON'
{
  "headers": [
    { "source": "/data/(.*)", "headers": [{ "key": "Cache-Control", "value": "public, max-age=300" }] },
    { "source": "/assets/(.*)", "headers": [{ "key": "Cache-Control", "value": "public, max-age=31536000, immutable" }] }
  ]
}
JSON
echo "Selesai: $out ($(du -sh "$out" | cut -f1))"

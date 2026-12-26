#!/bin/sh
# Redraws packaging/Catchword.icns from examples/icon.rs.
set -eu
cd "$(dirname "$0")/.."
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cargo run --quiet --example icon -- "$tmp/full.png"
mkdir "$tmp/i.iconset"
for s in 16 32 128 256 512; do
	sips -z $s $s "$tmp/full.png" --out "$tmp/i.iconset/icon_${s}x${s}.png" >/dev/null
	d=$((s * 2))
	sips -z $d $d "$tmp/full.png" --out "$tmp/i.iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$tmp/i.iconset" -o packaging/Catchword.icns
cp "$tmp/full.png" "${1:-/dev/null}" 2>/dev/null || true

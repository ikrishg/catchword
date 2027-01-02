#!/bin/sh
# Builds target/Catchword.app. With --universal it runs on Intel Macs as well.
# The version comes from Cargo.toml. Signed for this Mac only: release.sh signs
# for everyone else.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/Catchword.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
if [ "${1:-}" = --universal ]; then
	for t in aarch64-apple-darwin x86_64-apple-darwin; do
		cargo build --release --locked --bin catchword --target "$t"
	done
	lipo -create -output "$app/Contents/MacOS/catchword" \
		target/aarch64-apple-darwin/release/catchword target/x86_64-apple-darwin/release/catchword
else
	cargo build --release --locked --bin catchword
	cp target/release/catchword "$app/Contents/MacOS/"
fi
sed "s/@VERSION@/$version/g" packaging/Info.plist >"$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"
cp packaging/Catchword.icns LICENSE THIRD-PARTY.md "$app/Contents/Resources/"
cp packaging/catchword "$app/Contents/Resources/catchword"
chmod 755 "$app/Contents/Resources/catchword"
codesign --force --sign - "$app"
echo "Built $PWD/$app, version $version"

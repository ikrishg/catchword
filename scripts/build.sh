#!/bin/sh
# Builds target/Catchword.app. With --universal it runs on Intel Macs as well.
# The version comes from Cargo.toml. Signed for this Mac only: release.sh signs
# for everyone else.
#
# The app carries two Quick Look extensions, the preview and the icon, in
# Contents/PlugIns. Each runs a copy of the app's own program, sandboxed.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/Catchword.app
# Paths under this Mac's home folder and this folder are written as short ones
# in the program, so it does not carry the name of whoever built it. Flags the
# caller already set stay. Encoded, so a path with a space is one flag.
sep=$(printf '\037')
flags=${CARGO_ENCODED_RUSTFLAGS-}
if [ -z "$flags" ] && [ -n "${RUSTFLAGS:-}" ]; then
	flags=$(printf '%s' "$RUSTFLAGS" | tr -s ' \t\n' "$sep$sep$sep" | sed "s/^$sep//; s/$sep\$//")
fi
for m in "${CARGO_HOME:-$HOME/.cargo}=~/.cargo" "${RUSTUP_HOME:-$HOME/.rustup}=~/.rustup" "$HOME=~" "$PWD=."; do
	flags=${flags:+$flags$sep}--remap-path-prefix=$m
done
export CARGO_ENCODED_RUSTFLAGS=$flags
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
# Help > Markdown Sample opens a copy of this page; the app also carries it inside the program.
cp "packaging/Markdown Sample.md" "$app/Contents/Resources/"
cp packaging/catchword "$app/Contents/Resources/catchword"
chmod 755 "$app/Contents/Resources/catchword"
for x in Preview Thumbnail; do
	appex="$app/Contents/PlugIns/$x.appex"
	mkdir -p "$appex/Contents/MacOS"
	cp "$app/Contents/MacOS/catchword" "$appex/Contents/MacOS/"
	sed "s/@VERSION@/$version/g" "packaging/$x.plist" >"$appex/Contents/Info.plist"
	plutil -lint -s "$appex/Contents/Info.plist"
	codesign --force --sign - --entitlements packaging/QuickLook.entitlements "$appex"
done
codesign --force --sign - "$app"
echo "Built $PWD/$app, version $version"

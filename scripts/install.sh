#!/bin/sh
# Builds Catchword and puts it in ~/Applications. Signed for this Mac only.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app="$HOME/Applications/Catchword.app"
new="target/Catchword.app"
rm -rf "$new"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources" "$HOME/Applications"
cp packaging/Info.plist "$new/Contents/"
cp packaging/Catchword.icns "$new/Contents/Resources/"
cp target/release/catchword "$new/Contents/MacOS/"
codesign --force --sign - "$new"
rm -rf "$app"
mv "$new" "$app"
echo "Installed $app"

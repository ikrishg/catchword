#!/bin/sh
# Builds Catchword and puts it in ~/Applications. Signed for this Mac only.
# A copy that is running is left alone: quit it and run this again.
set -eu
cd "$(dirname "$0")/.."
cargo build --release
app="$HOME/Applications/Catchword.app"
new="target/Catchword.app"
rm -rf "$new"
mkdir -p "$new/Contents/MacOS" "$new/Contents/Resources" "$HOME/Applications"
cp packaging/Info.plist "$new/Contents/"
cp packaging/Catchword.icns LICENSE THIRD-PARTY.md "$new/Contents/Resources/"
cp target/release/catchword "$new/Contents/MacOS/"
codesign --force --sign - "$new"
if pgrep -f "$app/Contents/MacOS/" >/dev/null; then
	echo "Catchword is running, so it was not replaced. The new one is at $PWD/$new"
	exit 0
fi
rm -rf "$app"
mv "$new" "$app"
echo "Installed $app"

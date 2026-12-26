#!/bin/sh
# Builds Catchword and puts it in ~/Applications.
# A copy that is running is left alone: quit it and run this again.
set -eu
cd "$(dirname "$0")/.."
scripts/build.sh
app="$HOME/Applications/Catchword.app"
if pgrep -f "$app/Contents/MacOS/" >/dev/null; then
	echo "Catchword is running, so it was not replaced. Quit it and run this again."
	exit 1
fi
mkdir -p "$HOME/Applications"
rm -rf "$app"
mv target/Catchword.app "$app"
echo "Installed $app"

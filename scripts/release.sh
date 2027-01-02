#!/bin/sh
# Makes dist/Catchword-<version>.dmg, signed and notarised, and writes its
# version and checksum into the Homebrew cask. It publishes nothing.
#
#   scripts/release.sh             the real thing
#   scripts/release.sh --unsigned  a trial run without a certificate
#
# The certificate is the "Developer ID Application" one in your keychain. The
# login for Apple's notary is in the keychain too, put there once with
#   xcrun notarytool store-credentials catchword
# Other names: NOTARY_PROFILE for the login, TAP for the folder with the cask.
set -eu
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
profile=${NOTARY_PROFILE:-catchword}
cask=${TAP:-../homebrew-tap}/Casks/catchword.rb
app=target/Catchword.app
dmg=dist/Catchword-$version.dmg

signed=yes
[ "${1:-}" = --unsigned ] && signed=no
if [ $signed = yes ]; then
	id=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: .*\)"/\1/p' | head -1)
	[ -n "$id" ] || { echo "There is no Developer ID Application certificate in the keychain." >&2; exit 1; }
	xcrun notarytool history --keychain-profile "$profile" >/dev/null || {
		echo "Save the notary login first: xcrun notarytool store-credentials $profile" >&2
		exit 1
	}
	[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first." >&2; exit 1; }
fi

notarise() {
	xcrun notarytool submit "$1" --keychain-profile "$profile" --wait --timeout 30m | tee dist/notary.log
	grep -q 'status: Accepted' dist/notary.log || { echo "Apple did not accept $1." >&2; exit 1; }
}

cargo test --lib --locked
scripts/build.sh --universal
rm -rf dist
mkdir -p dist/disk
if [ $signed = yes ]; then
	# The Quick Look extensions inside are signed first, each with its sandbox.
	for x in "$app"/Contents/PlugIns/*.appex; do
		codesign --force --options runtime --timestamp --entitlements packaging/QuickLook.entitlements --sign "$id" "$x"
	done
	codesign --force --options runtime --timestamp --sign "$id" "$app"
	ditto -c -k --keepParent "$app" dist/app.zip
	notarise dist/app.zip
	xcrun stapler staple "$app"
	rm dist/app.zip
fi
ditto "$app" dist/disk/Catchword.app
ln -s /Applications dist/disk/Applications
hdiutil create -quiet -volname Catchword -srcfolder dist/disk -fs APFS -format ULMO "$dmg"
rm -rf dist/disk
if [ $signed = yes ]; then
	codesign --timestamp --sign "$id" "$dmg"
	notarise "$dmg"
	xcrun stapler staple "$dmg"
	spctl --assess --type open --context context:primary-signature --verbose "$dmg"
fi
sum=$(shasum -a 256 "$dmg" | cut -d ' ' -f 1)
echo "$dmg"
echo "sha256 $sum"
[ $signed = yes ] || { echo "Not signed, so the cask was left as it is."; exit 0; }
if [ -f "$cask" ]; then
	sed -i '' -e "s/^  version \".*\"/  version \"$version\"/" -e "s/^  sha256 \".*\"/  sha256 \"$sum\"/" "$cask"
	echo "Wrote both into $cask"
fi
echo "To publish: gh release create v$version $dmg --title \"Catchword $version\" --notes-file <notes>"

#!/bin/sh
# Tests the `catchword` command (packaging/catchword) without opening the app:
# `open` is replaced by a program that writes down what it was asked.
set -u
cd "$(dirname "$0")/.."
repo=$PWD
root=$(mktemp -d)
trap 'rm -rf "$root"' EXIT
app=$root/Fake.app
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$root/work" "$root/bin"
: >"$app/Contents/MacOS/catchword"
chmod +x "$app/Contents/MacOS/catchword"
cp "$repo/packaging/catchword" "$app/Contents/Resources/catchword"
printf '<key>CFBundleShortVersionString</key><string>7.7</string>\n' >"$app/Contents/Info.plist"
ln -s "$app/Contents/Resources/catchword" "$root/bin/catchword"
cat >"$root/opener" <<EOS
#!/bin/sh
if [ \$# -eq 2 ]; then echo "\$2" >>"$root/asked"; fi
shift 2
for a in "\$@"; do echo "\$a" >>"$root/asked"; done
EOS
chmod +x "$root/opener"
export CATCHWORD_OPEN=$root/opener CATCHWORD_DRAFTS=$root/drafts
work=$(cd "$root/work" && pwd -P)
cd "$work" || exit 1
cmd=$root/bin/catchword
failed=0
asked() { cat "$root/asked" 2>/dev/null; rm -f "$root/asked"; }
check() { # name, wanted, got
	if [ "$2" = "$3" ]; then echo "ok   $1"; else echo "FAIL $1"; echo "  wanted: $2"; echo "  got:    $3"; failed=1; fi
}

printf 'a\n' >notes.md
printf 'a\n' >"two words.md"
printf 'a\n' >"odd:7.md"
mkdir sub

$cmd notes.md
check "a file" "$work/notes.md" "$(asked)"

$cmd notes.md:20
check "a line" "catchword://open?path=$work/notes.md&line=20" "$(asked)"

$cmd notes.md:20:5
check "a line and a column" "catchword://open?path=$work/notes.md&line=20" "$(asked)"

$cmd "two words.md:3"
check "a name with a space" "catchword://open?path=$work/two%20words.md&line=3" "$(asked)"

$cmd "odd:7.md"
check "a name with a colon that is there" "$work/odd:7.md" "$(asked)"

$cmd notes.md:0
check "line 0 is no line" "$work/notes.md" "$(asked)"

$cmd notes.md two\ words.md
check "several files" "$work/notes.md
$work/two words.md" "$(asked)"

$cmd fresh.md
check "a new file is made, empty" "$work/fresh.md 0" "$(printf '%s %s' "$work/fresh.md" "$(wc -c <fresh.md | tr -d ' ')")"
check "and then opened" "$work/fresh.md" "$(asked)"

printf 'keep\n' >keep.md
$cmd keep.md:2 >/dev/null
check "an old file is left as it was" "keep" "$(cat keep.md)"
asked >/dev/null

$cmd sub/inner.md
check "a new file in a folder" "$work/sub/inner.md" "$(asked)"

$cmd nodir/x.md 2>/dev/null
check "no folder, no file" "1 no" "$? $([ -e nodir ] && echo yes || echo no)"
check "and nothing is opened" "" "$(asked)"

$cmd .
check "a folder" "$work" "$(asked)"

$cmd </dev/null
check "no name opens the app" "$(cd "$app" && pwd -P)" "$(asked)"

printf 'from a pipe\n' | $cmd
check "piped text is a file with no name" "$root/drafts/Untitled.md" "$(asked)"
check "holding the text" "from a pipe" "$(cat "$root/drafts/Untitled.md")"

printf 'again\n' | $cmd -
check "the next is numbered" "$root/drafts/Untitled 2.md" "$(asked)"

: | $cmd
check "nothing piped makes no file" "2" "$(ls "$root/drafts" | wc -l | tr -d ' ')"
asked >/dev/null

printf 'ignored\n' | $cmd notes.md
check "a name wins over a pipe" "$work/notes.md" "$(asked)"

check "version" "7.7" "$($cmd --version)"
$cmd --bogus 2>/dev/null
check "an unknown option" "2" "$?"

mkdir -p "$root/loose"
cp "$repo/packaging/catchword" "$root/loose/catchword"
"$root/loose/catchword" notes.md 2>/dev/null
check "a copy outside the app says so" "1" "$?"

exit $failed

#!/bin/sh
# Writes THIRD-PARTY.md: every crate in the app, with its licence text.
set -eu
cd "$(dirname "$0")/.."
cargo metadata --format-version 1 --locked --filter-platform aarch64-apple-darwin | python3 -c '
import glob, json, os, subprocess, sys
m = json.load(sys.stdin)
used = {l.split()[0] for l in subprocess.check_output(["cargo", "tree", "-e", "normal", "--prefix", "none", "--locked"], text=True).splitlines() if l.strip()}
print("# Third-party notices\n\nCatchword is built with these crates. Each is used under a licence that works with the GPL, version 3.\n")
texts = {}
for p in sorted(m["packages"], key=lambda p: p["name"]):
    if p["name"] == "catchword" or p["name"] not in used: continue
    d = os.path.dirname(p["manifest_path"])
    print("- [{0}]({1}) {2}: {3}".format(p["name"], p["repository"] or "https://crates.io/crates/" + p["name"], p["version"], p["license"]))
    for f in sorted(glob.glob(d + "/LICEN[SC]E*") + glob.glob(d + "/COPYING*") + glob.glob(d + "/NOTICE*")):
        if os.path.isfile(f): texts.setdefault(open(f, errors="replace").read().strip(), []).append(p["name"])
for t, names in texts.items():
    print("\n## " + ", ".join(sorted(set(names))) + "\n\n```text\n" + t.replace("```", "") + "\n```")
' > THIRD-PARTY.md

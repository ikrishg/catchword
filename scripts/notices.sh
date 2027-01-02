#!/bin/sh
# Writes THIRD-PARTY.md: every crate in the app, with its licence text.
set -eu
cd "$(dirname "$0")/.."
cargo metadata --format-version 1 --locked --filter-platform aarch64-apple-darwin | python3 -c '
import glob, json, os, subprocess, sys
m = json.load(sys.stdin)
used = {l.split()[0] for l in subprocess.check_output(["cargo", "tree", "-e", "normal", "--prefix", "none", "--locked"], text=True).splitlines() if l.strip()}
print("# Third-party notices\n\nCatchword is built with these crates. The code in each is used under a licence that works with the GPL, version 3. The fonts that come with some of them are kept whole and stay under the SIL Open Font License 1.1, which lets them be bundled with any software.\n")
# The KaTeX fonts in ratex-katex-fonts are not the crate'"'"'s MIT code: their own copyright line, as it is in the font files, goes with their licence.
KATEX = "Copyright (c) 2009-2010, Design Science, Inc. (<www.mathjax.org>)\nCopyright (c) 2014-2018 Khan Academy (<www.khanacademy.org>),\nwith Reserved Font Names KaTeX_AMS, KaTeX_Caligraphic, KaTeX_Fraktur, KaTeX_Main,\nKaTeX_Math, KaTeX_SansSerif, KaTeX_Script, KaTeX_Size1, KaTeX_Size2, KaTeX_Size3,\nKaTeX_Size4 and KaTeX_Typewriter."
texts, bare = {}, []
for p in sorted(m["packages"], key=lambda p: p["name"]):
    if p["name"] == "catchword" or p["name"] not in used: continue
    d = os.path.dirname(p["manifest_path"])
    print("- [{0}]({1}) {2}: {3}".format(p["name"], p["repository"] or "https://crates.io/crates/" + p["name"], p["version"], "MIT (the crate); SIL OFL 1.1 (the KaTeX fonts in it)" if p["name"] == "ratex-katex-fonts" else p["license"]))
    before = sum(map(len, texts.values()))
    for f in sorted(glob.glob(d + "/LICEN[SC]E*") + glob.glob(d + "/COPYING*") + glob.glob(d + "/*NOTICE*") + glob.glob(d + "/OFL*") + glob.glob(d + "/fonts/OFL*")):
        if os.path.isfile(f):
            t = open(f, errors="replace").read().strip()
            if p["name"] == "ratex-katex-fonts": t = KATEX + "\n\n" + t
            texts.setdefault(t, []).append(p["name"])
    # Its fonts have a licence file, its code does not.
    if sum(map(len, texts.values())) == before or p["name"] == "ratex-katex-fonts": bare.append("- {}: {}".format(p["name"], ", ".join(p["authors"]) or "its contributors"))
if bare:
    print("\n## Crates that come without a licence file\n\nThey are used under the MIT licence they name, or the MIT part of a choice. Copyright of each belongs to:\n\n" + "\n".join(bare))
    print("""\n```text\nPermission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the \"Software\"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:\n\nThe above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.\n\nTHE SOFTWARE IS PROVIDED \"AS IS\", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.\n```""")
for t, names in texts.items():
    print("\n## " + ", ".join(sorted(set(names))) + "\n\n```text\n" + t.replace("```", "") + "\n```")
' > THIRD-PARTY.md
cat >>THIRD-PARTY.md <<'EOF'

## Typefaces of the website

IM FELL Great Primer by Igino Marini and Libre Caslon Text by Pablo Impallari, under the SIL Open Font License 1.1. Its text is in [docs/assets/OFL.txt](docs/assets/OFL.txt). They are not in the app.
EOF

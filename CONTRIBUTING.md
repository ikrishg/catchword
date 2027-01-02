# Contributing

Bug reports are welcome. A short file that shows the problem helps most; leave out anything private.

Before a larger change, open an issue. Catchword stays small on purpose: new things go in menus and shortcuts, and never open by themselves.

```sh
cargo fmt
cargo clippy
cargo test
```

There is no automated check on GitHub, so please run these yourself.

To try the real window, build with `--features dev` and point `CATCHWORD_SCRIPT` at a file of commands. `src/dev.rs` lists them. `fuzz 1 300` makes 300 random edits and takes them all back; the text must end as it began. That build keeps its drafts and clipboard to itself.

`scripts/build.sh` puts the two Quick Look extensions inside `target/Catchword.app`. To try them from there, tell the Mac about that copy, and take it back afterwards:

```sh
lsregister=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
$lsregister -f target/Catchword.app
pluginkit -a target/Catchword.app/Contents/PlugIns/*.appex
qlmanage -p some.md                   # the preview
qlmanage -t -x -s 512 -o /tmp some.md # the icon, as Finder asks for it
pluginkit -r target/Catchword.app/Contents/PlugIns/*.appex
$lsregister -u target/Catchword.app
```

Help > Markdown Sample is one page, `packaging/Markdown Sample.md`, that shows every kind of Markdown the app reads. When you add a kind, add its section there: a `## Heading`, a short word on what it is, the example, and where its switch is in Settings. The Help menu lists the sections by itself. Then add a line to `KINDS` in `src/help.rs` for each row the feature list gets, naming the section that shows it; `cargo test` fails until you do, and it also draws each diagram and formula of the page and follows its links. A new switch in Settings says which section is its own with `.about("Heading")`, and gets the ? beside it. `scripts/build.sh` copies the page into the app; it is also carried inside the program, so `cargo run` and the dev build find it.

Contributions are under the GPL, version 3, like the rest.

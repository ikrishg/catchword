# Contributing

Bug reports are welcome. A short file that shows the problem helps most; leave out anything private.

Before a larger change, open an issue. Catchword stays small on purpose: new things go in menus and shortcuts, and never open by themselves.

```sh
cargo fmt
cargo clippy
cargo test --lib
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

Contributions are under the GPL, version 3, like the rest.

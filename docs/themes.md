# Themes

A theme is a small text file ending in `.theme`. Choose View, Theme, Open Themes Folder: the first time, an example is put there to change. New themes show up in the menu straight away.

Each line is `name = value`. Lines that start with `#` are notes. Whatever you leave out stays as in the first theme, except that `line` and `wash` follow `ink`. Give it a name that no other theme has.

| Name | What it sets |
| --- | --- |
| `name` | What the menu calls it |
| `paper` | The page |
| `ink` | The text |
| `soft` | Quieter text: marks, notes, next heading |
| `accent` | Links, the cursor, unticked boxes |
| `select` | Selected text |
| `mark` | Highlighted text |
| `leaf` | Strings in code |
| `line` | Rules and borders |
| `wash` | The ground behind code and the sidebar |
| `font` | Font family for text, or `system` |
| `code-font` | Font family for code |
| `width` | Widest line, in text sizes, from 20 to 80 |

A colour is `#RGB`, `#RRGGBB` or `#RRGGBBAA`. Give one for both, or two with a comma: light, then dark.

Typora's themes are web style sheets and cannot be used here, because Catchword draws its page itself and has no web view.

---
title: Everything Catchword can show
date: 2026-12-28
tags: [test, markdown, tables, maths]
authors:
  - Ada Example
  - Ben Sample
draft: false
---

# Everything Catchword can show

A test file for every kind of block and mark. All names are made up.

[TOC]

## Headings

# Heading 1
## Heading 2
### Heading 3
#### Heading 4
##### Heading 5
###### Heading 6

Setext heading one
==================

Setext heading two
------------------

## Text marks

A paragraph with **bold**, *italic*, ***bold italic***, ~~strike-through~~, `code span`, ==highlight==, H~2~O, x^2^, and a hard break at the end of this line  
that continues here. Escaped marks: \*not italic\*, \`not code\`.

Links: an [inline link](https://example.com "A title"), a [reference link][ref], a [shortcut ref], an autolink <https://example.com/auto>, a bare https://example.com/bare address and an email <ada@example.com>.

[ref]: https://example.com/reference
[shortcut ref]: https://example.com/shortcut "Shortcut title"

## Pictures

A local picture: ![A blue placeholder](images/placeholder.png "Local picture")

A picture from the web: ![Web placeholder](https://example.com/missing.png)

A picture that is missing: ![Not there](images/not-there.png)

## Footnotes

A sentence with a footnote.[^1] And a second one.[^second]

[^1]: The first footnote, short.
[^second]: The second footnote has more text,
    and a second line with `code`.

## Task lists

- [ ] An open task
- [x] A finished task
- [ ] A task with **bold** and a [link](https://example.com)
  - [x] A nested finished task
  - [ ] A nested open task

## Lists

- Bullet one
- Bullet two
  - Nested bullet
    - A third level
- Bullet three

1. First
2. Second
   1. Nested numbered
   2. Another
3. Third

1. Numbered with bullets below
   - a bullet inside
   - another bullet
2. Next number

- Bullet with a paragraph

  The second paragraph of the same item.

- Bullet with a code block:

  ```sh
  echo "inside a list"
  ```

## Block quotes

> A quote with **bold** text.
>
> > A nested quote.
> > It has two lines.
>
> - A list inside a quote
> - A second item
>
> Back in the quote.

> [!NOTE]
> A note alert.

> [!WARNING]
> A warning alert.

## Code

A fenced block with a language:

```rust
fn main() {
    let names = ["Ada", "Ben"];
    for n in names {
        println!("Hello, {n}!");
    }
}
```

```python
def add(a, b):
    return a + b  # a comment
```

```
A fence with no language
```

Indented code:

    four spaces
    make a code block

## Rules

Above the rule.

---

Between the rules.

***

Below the rules.

## Maths

Inline maths: $x$, $e^{i\pi} + 1 = 0$ and $\frac{a}{b}$ in a sentence.

Display maths:

$$
\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}
$$

$$
\sum_{k=1}^{n} k = \frac{n(n+1)}{2}
$$

## Diagram

```mermaid
flowchart LR
  A[Write] --> B{Read?}
  B -- yes --> C[Done]
  B -- no --> A
```

## HTML

<details>
<summary>A details block</summary>

Hidden text inside.

</details>

Line one<br>after a break.

<!-- A comment that is not shown -->

## Small table

| Name | Role |
| :--- | ---: |
| Ada  | Writer |
| Ben  | Editor |

## Table with marks in cells

| Style | Example | Notes |
| --- | --- | --- |
| Code | `let x = 1;` | `code` in a cell |
| Bold | **bold words** | a **bold** word in text |
| Italic | *italic words* | an *italic* word |
| Strike | ~~struck~~ | ~~old~~ new |
| Link | [a link](https://example.com) | see [docs](https://example.com/docs) |
| Task | [ ] | [x] |
| Mixed | **bold** and `code` and [link](https://example.com) and *italic* | all in one cell, wrapping over several lines because it is long |

## Table with maths in a cell

| Name | Formula | Value |
| --- | --- | --- |
| Circle | $\pi r^2$ | area |
| Sum | $\sum_{k=1}^{n} k$ | $\frac{n(n+1)}{2}$ |
| Euler | $e^{i\pi} = -1$ | identity |

## Table with a picture in a cell

| Picture | Caption |
| --- | --- |
| ![blue](images/placeholder.png) | A blue placeholder |
| ![blue again](images/placeholder.png) | The same picture, second row |

## Table with a long word

| Word | Meaning |
| --- | --- |
| Pneumonoultramicroscopicsilicovolcanoconiosis_and_then_some_more_letters_to_make_it_wider_than_any_column | A very long word |
| https://example.com/a/very/long/address/that/has/no/spaces/in/it/at/all/and/keeps/going/on/and/on | A long address |
| short | short |

## Large table (30 rows, 8 columns)

| Id | Name | City | Team | Score | Status | Updated | Notes |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Dev | Westford | Green | 57 | review | 2026-11-19 | note 1 about row 1 |
| 2 | Ben | Westford | Blue | 70 | stalled | 2026-09-08 | note 2 about row 2 |
| 3 | Dev | Hillcrest | Gold | 60 | done | 2026-04-21 | note 3 about row 3 |
| 4 | Cleo | Westford | Gold | 11 | open | 2026-03-25 | note 4 about row 4 |
| 5 | Jon | Northvale | Red | 13 | stalled | 2026-08-20 | note 5 about row 5 |
| 6 | Gia | Hillcrest | Gold | 83 | review | 2026-03-12 | note 6 about row 6 |
| 7 | Ben | Northvale | Green | 73 | done | 2026-05-22 | note 7 about row 7 |
| 8 | Gia | Lakeside | Gold | 74 | review | 2026-10-12 | note 8 about row 8 |
| 9 | Iris | Westford | Gold | 84 | done | 2026-06-22 | note 9 about row 9 |
| 10 | Ada | Lakeside | Green | 99 | stalled | 2026-09-19 | note 10 about row 10 |
| 11 | Jon | Northvale | Green | 91 | stalled | 2026-05-04 | note 11 about row 11 |
| 12 | Ben | Hillcrest | Gold | 21 | stalled | 2026-02-14 | note 12 about row 12 |
| 13 | Cleo | Northvale | Red | 64 | review | 2026-02-02 | note 13 about row 13 |
| 14 | Jon | Westford | Blue | 58 | stalled | 2026-09-09 | note 14 about row 14 |
| 15 | Iris | Eastport | Blue | 49 | open | 2026-02-04 | note 15 about row 15 |
| 16 | Jon | Westford | Blue | 35 | review | 2026-05-20 | note 16 about row 16 |
| 17 | Elin | Eastport | Blue | 53 | stalled | 2026-06-05 | note 17 about row 17 |
| 18 | Gia | Hillcrest | Gold | 76 | review | 2026-11-28 | note 18 about row 18 |
| 19 | Jon | Westford | Blue | 89 | stalled | 2026-07-21 | note 19 about row 19 |
| 20 | Dev | Lakeside | Gold | 43 | stalled | 2026-09-11 | note 20 about row 20 |
| 21 | Ada | Hillcrest | Red | 12 | review | 2026-10-19 | note 21 about row 21 |
| 22 | Cleo | Northvale | Red | 69 | stalled | 2026-11-12 | note 22 about row 22 |
| 23 | Jon | Lakeside | Gold | 12 | open | 2026-11-01 | note 23 about row 23 |
| 24 | Finn | Lakeside | Gold | 48 | stalled | 2026-03-12 | note 24 about row 24 |
| 25 | Cleo | Lakeside | Red | 86 | stalled | 2026-05-26 | note 25 about row 25 |
| 26 | Gia | Northvale | Blue | 82 | done | 2026-05-17 | note 26 about row 26 |
| 27 | Dev | Lakeside | Green | 51 | done | 2026-11-14 | note 27 about row 27 |
| 28 | Ben | Northvale | Red | 52 | done | 2026-08-26 | note 28 about row 28 |
| 29 | Cleo | Northvale | Red | 93 | done | 2026-10-15 | note 29 about row 29 |
| 30 | Elin | Eastport | Blue | 14 | done | 2026-06-26 | note 30 about row 30 |

## Text from other scripts and emoji

Emoji: 😀 🎉 👍 🚀 ❤️ 🇬🇧 and a shortcode :tada:.

CJK: 日本語の文章です。これはテストです。 中文句子用来测试。 한국어 문장입니다.

Right to left: هذا اختبار للنص من اليمين إلى اليسار. זה מבחן.

Devanagari: यह एक परीक्षण वाक्य है।

## A very long line

word1 word2 word3 word4 word5 word6 word7 word8 word9 word10 word11 word12 word13 word14 word15 word16 word17 word18 word19 word20 word21 word22 word23 word24 word25 word26 word27 word28 word29 word30 word31 word32 word33 word34 word35 word36 word37 word38 word39 word40 word41 word42 word43 word44 word45 word46 word47 word48 word49 word50 word51 word52 word53 word54 word55 word56 word57 word58 word59 word60 word61 word62 word63 word64 word65 word66 word67 word68 word69 word70 word71 word72 word73 word74 word75 word76 word77 word78 word79 word80 word81 word82 word83 word84 word85 word86 word87 word88 word89 word90 word91 word92 word93 word94 word95 word96 word97 word98 word99 word100 word101 word102 word103 word104 word105 word106 word107 word108 word109 word110 word111 word112 word113 word114 word115 word116 word117 word118 word119 word120 word121 word122 word123 word124 word125 word126 word127 word128 word129 word130 word131 word132 word133 word134 word135 word136 word137 word138 word139 word140 word141 word142 word143 word144 word145 word146 word147 word148 word149 word150 word151 word152 word153 word154 word155 word156 word157 word158 word159 word160 word161 word162 word163 word164 word165 word166 word167 word168 word169 word170 word171 word172 word173 word174 word175 word176 word177 word178 word179 word180 word181 word182 word183 word184 word185 word186 word187 word188 word189 word190 word191 word192 word193 word194 word195 word196 word197 word198 word199 word200 word201 word202 word203 word204 word205 word206 word207 word208 word209 word210 word211 word212 word213 word214 word215 word216 word217 word218 word219 word220 word221 word222 word223 word224 word225 word226 word227 word228 word229 word230 word231 word232 word233 word234 word235 word236 word237 word238 word239 word240 word241 word242 word243 word244 word245 word246 word247 word248 word249 word250 word251 word252 word253 word254 word255 word256 word257 word258 word259 word260 word261 word262 word263 word264 word265 word266 word267 word268 word269 word270 word271 word272 word273 word274 word275 word276 word277 word278 word279 word280 word281 word282 word283 word284 word285 word286 word287 word288 word289 word290 word291 word292 word293 word294 word295 word296 word297 word298 word299 word300 word301 word302 word303 word304 word305 word306 word307 word308 word309 word310 word311 word312 word313 word314 word315 word316 word317 word318 word319 word320 word321 word322 word323 word324 word325 word326 word327 word328 word329 word330 word331 word332 word333 word334 word335 word336 word337 word338 word339 word340 word341 word342 word343 word344 word345 word346 word347 word348 word349 word350 word351 word352 word353 word354 word355 word356 word357 word358 word359 word360 word361 word362 word363 word364 word365 word366 word367 word368 word369 word370 word371 word372 word373 word374 word375 word376 word377 word378 word379 word380 word381 word382 word383 word384 word385 word386 word387 word388 word389 word390 word391 word392 word393 word394 word395 word396 word397 word398 word399 word400

A very long line with no spaces: abcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghijabcdefghij

## The end

Last paragraph.

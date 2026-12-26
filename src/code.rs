//! Colours for code: comments, strings and the words of the language. Small on
//! purpose; it reads one line at a time and never needs the whole block.

use std::ops::Range;

/// Flags for runs in lines of code.
pub const COMMENT: u16 = 1 << 13;
pub const STRING: u16 = 1 << 14;
pub const WORD: u16 = 1 << 15;

#[derive(Debug)]
pub struct Lang {
    names: &'static str,
    line: &'static [&'static str],
    block: Option<(&'static str, &'static str)>,
    quotes: &'static str,
    /// Quotes that go on over several lines.
    long: &'static [&'static str],
    words: &'static str,
    kind: Style,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Plain,
    NoCase,
    Tags,
    Diff,
    /// A name before a colon or an equals sign is the word.
    Keys,
}

const C: Option<(&str, &str)> = Some(("/*", "*/"));
const LANGS: &[Lang] = &[
    Lang {
        names: "rust rs",
        line: &["//"],
        block: C,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while",
    },
    Lang {
        names: "javascript js jsx mjs cjs typescript ts tsx node",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &["`"],
        kind: Style::Plain,
        words: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in infer instanceof interface keyof let namespace never new null number of private protected public readonly return satisfies set static string super switch this throw true try type typeof undefined unknown var void while with yield",
    },
    Lang {
        names: "python py python3",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &["\"\"\"", "'''"],
        kind: Style::Plain,
        words: "False None True and as assert async await break case class continue def del elif else except finally for from global if import in is lambda match nonlocal not or pass raise return self try while with yield",
    },
    Lang {
        names: "go golang",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &["`"],
        kind: Style::Plain,
        words: "any bool break byte case chan const continue default defer else error fallthrough false float64 for func go goto if import int interface map nil package range return rune select string struct switch true type var",
    },
    Lang {
        names: "c h cpp c++ cc hpp objc objective-c arduino glsl cuda",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "auto bool break case catch char class const constexpr continue default define delete do double else endif enum explicit extern false float for friend goto if ifdef ifndef include inline int long namespace new noexcept nullptr operator override private protected public return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while",
    },
    Lang {
        names: "java kotlin kt kts scala csharp cs c# dart groovy gradle",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "abstract as async await base bool boolean break byte case catch char class companion const continue data def default do double else enum extends extends false final finally float for foreach fun get if implements import in instanceof int interface internal is late lateinit let long match namespace new null object of open operator out override package private protected public readonly record required return sealed set short static string String struct super suspend switch this throw throws trait true try using val var virtual void when where while with yield",
    },
    Lang {
        names: "swift",
        line: &["//"],
        block: C,
        quotes: "\"",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "Any Self actor as associatedtype async await break case catch class continue default defer deinit do else enum extension fallthrough false fileprivate final for func get guard if import in indirect init inout internal is isolated lazy let mutating nil nonisolated open operator override private protocol public repeat required rethrows return self set some static struct subscript super switch throw throws true try typealias unowned var weak where while",
    },
    Lang {
        names: "ruby rb",
        line: &["#"],
        block: Some(("=begin", "=end")),
        quotes: "\"'`",
        long: &[],
        kind: Style::Plain,
        words: "alias and begin break case class def defined? do else elsif end ensure false for if in module next nil not or redo require rescue retry return self super then true undef unless until when while yield",
    },
    Lang {
        names: "php",
        line: &["//", "#"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "abstract and array as bool break case catch class clone const continue declare default do echo else elseif enum extends false final finally fn for foreach function global if implements include instanceof int interface match namespace new null or print private protected public readonly require return self static string switch this throw trait true try use var void while yield",
    },
    Lang {
        names: "bash sh shell zsh fish console shellsession terminal",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "alias case cd do done echo elif else esac eval exec exit export false fi for function if in local read return set shift source sudo test then true unset until while",
    },
    Lang {
        names: "powershell ps1",
        line: &["#"],
        block: Some(("<#", "#>")),
        quotes: "\"'",
        long: &[],
        kind: Style::NoCase,
        words: "begin break catch class continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until using while",
    },
    Lang {
        names: "sql mysql postgres postgresql sqlite plsql",
        line: &["--", "#"],
        block: C,
        quotes: "'\"",
        long: &[],
        kind: Style::NoCase,
        words: "add all alter and any as asc begin between by cascade case check column commit constraint create cross database default delete desc distinct drop else end except exists false foreign from full function grant group having if in index inner insert intersect into is join key left like limit not null offset on or order outer over partition primary references returning right rollback row select set table then transaction trigger true truncate union unique update using values view when where with",
    },
    Lang { names: "html xml svg xhtml vue svelte astro plist jsp", line: &[], block: Some(("<!--", "-->")), quotes: "\"'", long: &[], kind: Style::Tags, words: "" },
    Lang { names: "css scss sass less postcss", line: &["//"], block: C, quotes: "\"'", long: &[], kind: Style::Keys, words: "" },
    Lang { names: "json json5 jsonc", line: &["//"], block: C, quotes: "\"", long: &[], kind: Style::Plain, words: "true false null" },
    Lang { names: "yaml yml", line: &["#"], block: None, quotes: "\"'", long: &[], kind: Style::Keys, words: "" },
    Lang { names: "toml ini conf properties env dotenv cfg editorconfig", line: &["#", ";"], block: None, quotes: "\"'", long: &["\"\"\"", "'''"], kind: Style::Keys, words: "" },
    Lang {
        names: "lua",
        line: &["--"],
        block: Some(("--[[", "]]")),
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
    },
    Lang { names: "r", line: &["#"], block: None, quotes: "\"'", long: &[], kind: Style::Plain, words: "break else FALSE for function if in library NA next NULL repeat return TRUE while" },
    Lang {
        names: "perl pl",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "and die do else elsif eval for foreach if last local my next no not or our package print return sub undef unless until use while",
    },
    Lang {
        names: "haskell hs elm purescript",
        line: &["--"],
        block: Some(("{-", "-}")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "as case class data default deriving do else exposing forall foreign if import in infix infixl infixr instance let module newtype of port qualified then type where",
    },
    Lang {
        names: "elixir ex exs erlang",
        line: &["#", "%"],
        block: None,
        quotes: "\"'",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "after alias and case catch cond def defimpl defmacro defmodule defp defprotocol defstruct do else end false fn for if import in nil not or quote raise receive require rescue true try unless unquote use when with",
    },
    Lang {
        names: "clojure clj lisp scheme racket elisp",
        line: &[";"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "and case cond def defmacro defn defun do else false fn for if lambda let loop nil not ns or recur require set true when",
    },
    Lang {
        names: "ocaml ml fsharp fs",
        line: &["//"],
        block: Some(("(*", "*)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "and as begin class do done else end exception false for fun function if in inherit let match method module mutable new object of open private rec sig struct then true try type val when while with yield",
    },
    Lang {
        names: "zig",
        line: &["//"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "and break catch comptime const continue defer else enum errdefer error export extern false fn for if inline null or orelse packed pub return struct switch test true try undefined union unreachable usingnamespace var volatile while",
    },
    Lang { names: "nix", line: &["#"], block: C, quotes: "\"", long: &["''"], kind: Style::Plain, words: "assert else false if import in inherit let null or rec then true with" },
    Lang {
        names: "graphql gql proto protobuf",
        line: &["#", "//"],
        block: C,
        quotes: "\"",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "enum extend false fragment implements import input interface message mutation null on oneof option optional package query repeated required returns rpc scalar schema service subscription syntax true type union",
    },
    Lang {
        names: "dockerfile docker containerfile",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "ADD ARG AS CMD COPY ENTRYPOINT ENV EXPOSE FROM HEALTHCHECK LABEL ONBUILD RUN SHELL STOPSIGNAL USER VOLUME WORKDIR",
    },
    Lang {
        names: "makefile make cmake just justfile",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "define else endef endif endif export if ifdef ifeq ifndef ifneq include",
    },
    Lang { names: "hcl terraform tf", line: &["#", "//"], block: C, quotes: "\"", long: &[], kind: Style::Keys, words: "" },
    Lang {
        names: "solidity sol",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "address bool bytes constructor contract else emit enum event external false for function if import interface internal is library mapping memory modifier payable pragma private public pure require return returns revert string struct true uint uint256 using view virtual while",
    },
    Lang { names: "diff patch", line: &[], block: None, quotes: "", long: &[], kind: Style::Diff, words: "" },
];

/// Every name a language goes by, for completion.
pub fn names() -> impl Iterator<Item = &'static str> {
    LANGS.iter().filter_map(|l| l.names.split(' ').next()).chain(["mermaid", "math", "typescript", "json", "text"])
}

/// The language named after the backticks, if it is one of these.
pub fn lang(info: &str) -> Option<&'static Lang> {
    let n = info.trim().trim_start_matches("{").trim_start_matches('.');
    let n = n.split([' ', ',', '{', '}', ':']).next()?.to_ascii_lowercase();
    if n.is_empty() {
        return None;
    }
    LANGS.iter().find(|l| l.names.split(' ').any(|m| m == n))
}

/// What a line of code goes on with from the one before.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum State {
    #[default]
    Plain,
    /// Inside a comment that ends with this.
    Comment(&'static str),
    String(&'static str),
    Tag,
}

pub fn colour(l: &'static Lang, s: &str, state: &mut State) -> Vec<(Range<usize>, u16)> {
    let mut out: Vec<(Range<usize>, u16)> = Vec::new();
    let b = s.as_bytes();
    if l.kind == Style::Diff {
        let f = match b.first() {
            Some(b'+') => STRING,
            Some(b'-') => COMMENT,
            Some(b'@') => WORD,
            _ => return out,
        };
        out.push((0..s.len(), f));
        return out;
    }
    let mut at = 0;
    let word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '?' | '#') && (c == '_' || c == '$');
    let mut keyed = false;
    while at < s.len() {
        match *state {
            State::Comment(end) | State::String(end) => {
                let f = if matches!(*state, State::Comment(_)) { COMMENT } else { STRING };
                let to = s[at..].find(end).map(|i| at + i + end.len());
                out.push((at..to.unwrap_or(s.len()), f));
                match to {
                    Some(t) => {
                        at = t;
                        *state = State::Plain;
                    }
                    None => return out,
                }
                continue;
            }
            _ => {}
        }
        let rest = &s[at..];
        if let Some((open, close)) = l.block
            && rest.starts_with(open)
        {
            let to = rest[open.len()..].find(close).map(|i| at + open.len() + i + close.len());
            out.push((at..to.unwrap_or(s.len()), COMMENT));
            match to {
                Some(t) => at = t,
                None => {
                    *state = State::Comment(close);
                    return out;
                }
            }
            continue;
        }
        // `http://` and `#fff` are not comments.
        let before = s[..at].chars().next_back();
        let starts = |c: &str| rest.starts_with(c) && (before.is_none_or(|p| p.is_whitespace() || (c.len() > 1 && p != ':') || matches!(p, ';' | '{' | '}' | '(' | ')')));
        if let Some(c) = l.line.iter().find(|c| starts(c))
            && !(l.names.starts_with("css") && c.len() < 2)
        {
            out.push((at..s.len(), COMMENT));
            return out;
        }
        if let Some(q) = l.long.iter().find(|q| rest.starts_with(**q)) {
            let to = rest[q.len()..].find(q).map(|i| at + q.len() + i + q.len());
            out.push((at..to.unwrap_or(s.len()), STRING));
            match to {
                Some(t) => at = t,
                None => {
                    *state = State::String(q);
                    return out;
                }
            }
            continue;
        }
        let c = rest.chars().next().unwrap_or(' ');
        if l.kind == Style::Tags {
            if *state == State::Tag {
                if c == '>' || rest.starts_with("/>") {
                    let n = if c == '>' { 1 } else { 2 };
                    out.push((at..at + n, WORD));
                    *state = State::Plain;
                    at += n;
                    continue;
                }
            } else if c == '<' {
                let n = 1 + rest[1..].find(|c: char| !(c.is_alphanumeric() || matches!(c, '/' | '-' | ':' | '!' | '?' | '.'))).unwrap_or(rest.len() - 1);
                if n > 1 {
                    out.push((at..at + n, WORD));
                    *state = State::Tag;
                }
                at += n;
                continue;
            } else {
                at += c.len_utf8();
                continue;
            }
        }
        if l.quotes.contains(c) && !(c == '\'' && before.is_some_and(char::is_alphanumeric)) {
            let mut end = None;
            let mut skip = false;
            for (i, d) in rest.char_indices().skip(1) {
                if skip {
                    skip = false;
                } else if d == '\\' {
                    skip = true;
                } else if d == c {
                    end = Some(i + 1);
                    break;
                }
            }
            // A quote that is not closed is only a mark, as in `don't`.
            let n = end.unwrap_or(1);
            if end.is_some() {
                // A name in quotes before a colon is a key.
                let key = rest[n..].trim_start().starts_with(':') && l.names.starts_with("json");
                out.push((at..at + n, if key { WORD } else { STRING }));
            }
            at += n;
            continue;
        }
        if word(c) {
            let n = rest.find(|c| !word(c) && !(l.kind == Style::Keys && matches!(c, '-' | '.'))).unwrap_or(rest.len());
            let w = &rest[..n];
            let hit = match l.kind {
                Style::NoCase => l.words.split(' ').any(|k| k.eq_ignore_ascii_case(w)),
                Style::Keys => !keyed && rest[n..].trim_start().starts_with([':', '=']),
                Style::Tags => false,
                _ => l.words.split(' ').any(|k| k == w) && before != Some('.'),
            };
            if hit {
                keyed = l.kind == Style::Keys && !l.names.starts_with("css");
                out.push((at..at + n, WORD));
            }
            at += n;
            continue;
        }
        at += c.len_utf8();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn show(name: &str, src: &str) -> String {
        let l = lang(name).unwrap();
        let mut st = State::default();
        src.lines()
            .map(|s| {
                let c = colour(l, s, &mut st);
                c.iter()
                    .map(|(r, f)| {
                        format!(
                            "{}{}",
                            match *f {
                                COMMENT => 'c',
                                STRING => 's',
                                _ => 'w',
                            },
                            &s[r.clone()]
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("|")
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn code_is_coloured() {
        assert_eq!(show("rust", "let a = \"x\\\"y\"; // hé\n/* a\nb */ fn"), "wlet|s\"x\\\"y\"|c// hé\nc/* a\ncb */|wfn");
        assert_eq!(show("js", "const u = 'http://a'; `a\nb` + x.for"), "wconst|s'http://a'|s`a\nsb`");
        assert_eq!(show("python", "def f(): \"\"\"doc\nmore\"\"\" # é"), "wdef|s\"\"\"doc\nsmore\"\"\"|c# é");
        assert_eq!(show("yaml", "a-b: true # x\nurl: http://x"), "wa-b|c# x\nwurl");
        assert_eq!(show("json", "{\"a\": \"b\", \"c\": null}"), "w\"a\"|s\"b\"|w\"c\"|wnull");
        assert_eq!(show("html", "<a href=\"x\">it's</a>"), "w<a|s\"x\"|w>|w</a|w>");
        assert_eq!(show("css", "a { color: #fff; }"), "wcolor");
        assert_eq!(show("sql", "Select 'a' FROM t -- x"), "wSelect|s'a'|wFROM|c-- x");
        assert!(lang("nothing").is_none());
    }
}

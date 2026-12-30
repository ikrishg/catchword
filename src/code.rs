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
        names: "rust rs ron cairo move sway",
        line: &["//"],
        block: C,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type union unsafe use where while",
    },
    Lang {
        names: "javascript js jsx mjs cjs typescript ts tsx node es es6 ecmascript javascriptreact typescriptreact mts cts deno flow jscript",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &["`"],
        kind: Style::Plain,
        words: "abstract any as async await boolean break case catch class const continue debugger declare default delete do else enum export extends false finally for from function get if implements import in infer instanceof interface keyof let namespace never new null number of private protected public readonly return satisfies set static string super switch this throw true try type typeof undefined unknown var void while with yield",
    },
    Lang {
        names: "python py python3 py3 pyi pyw sage starlark bzl bazel gyp cython pyx mojo xonsh snakemake gdscript gd vyper",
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
        names: "c h cpp c++ cc hpp cxx hxx hh h++ objc objective-c objectivec objective-c++ objc++ objcpp mm arduino ino glsl cuda cu cuh metal hlsl opencl wgsl vala squirrel nut pawn d dlang ispc",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "auto bool break case catch char class const constexpr continue default define delete do double else endif enum explicit extern false float for friend goto if ifdef ifndef include inline int long namespace new noexcept nullptr operator override private protected public return short signed sizeof static struct switch template this throw true try typedef typename union unsigned using virtual void volatile while",
    },
    Lang {
        names: "java kotlin kt kts scala sbt csharp cs c# cake csx dart groovy gvy jenkinsfile gradle apex haxe hx processing pde actionscript as3 ballerina bal chapel chpl ceylon gosu xtend",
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
        names: "ruby rb rake gemspec podspec jbuilder crystal cr",
        line: &["#"],
        block: Some(("=begin", "=end")),
        quotes: "\"'`",
        long: &[],
        kind: Style::Plain,
        words: "alias and begin break case class def defined? do else elsif end ensure false for if in module next nil not or redo require rescue retry return self super then true undef unless until when while yield",
    },
    Lang {
        names: "php php3 php4 php5 php7 php8 phtml hack",
        line: &["//", "#"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "abstract and array as bool break case catch class clone const continue declare default do echo else elseif enum extends false final finally fn for foreach function global if implements include instanceof int interface match namespace new null or print private protected public readonly require return self static string switch this throw trait true try use var void while yield",
    },
    Lang {
        names: "bash sh shell zsh fish ksh csh tcsh bats ebuild eclass pkgbuild shellscript shell-script sh-session console shellsession terminal nushell nu",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "alias case cd do done echo elif else esac eval exec exit export false fi for function if in local read return set shift source sudo test then true unset until while",
    },
    Lang {
        names: "powershell ps1 pwsh psm1 psd1 posh",
        line: &["#"],
        block: Some(("<#", "#>")),
        quotes: "\"'",
        long: &[],
        kind: Style::NoCase,
        words: "begin break catch class continue do else elseif end exit filter finally for foreach function if in param process return switch throw trap try until using while",
    },
    Lang {
        names: "sql mysql postgres postgresql sqlite plsql plpgsql pgsql tsql t-sql mssql mariadb hiveql hql sqlpl db2 cql",
        line: &["--", "#"],
        block: C,
        quotes: "'\"",
        long: &[],
        kind: Style::NoCase,
        words: "add all alter and any as asc begin between by cascade case check column commit constraint create cross database default delete desc distinct drop else end except exists false foreign from full function grant group having if in index inner insert intersect into is join key left like limit not null offset on or order outer over partition primary references returning right rollback row select set table then transaction trigger true truncate union unique update using values view when where with",
    },
    Lang {
        names: "html htm xml svg xhtml vue svelte astro plist jsp xaml xsl xslt xsd rss atom wsdl mathml markup handlebars hbs mustache ejs erb rhtml twig liquid jinja jinja2 django njk nunjucks razor cshtml blade gohtml tmpl kml gpx csproj fsproj vcxproj resx storyboard xib mxml coldfusion cfm marko",
        line: &[],
        block: Some(("<!--", "-->")),
        quotes: "\"'",
        long: &[],
        kind: Style::Tags,
        words: "",
    },
    Lang { names: "css scss sass less postcss pcss stylus styl", line: &["//"], block: C, quotes: "\"'", long: &[], kind: Style::Keys, words: "" },
    Lang {
        names: "json json5 jsonc jsonl ndjson geojson topojson webmanifest har ipynb jupyter json-ld jsonld hjson avsc",
        line: &["//"],
        block: C,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "true false null",
    },
    Lang { names: "yaml yml raml sls", line: &["#"], block: None, quotes: "\"'", long: &[], kind: Style::Keys, words: "" },
    Lang {
        names: "toml ini dosini conf properties env dotenv cfg editorconfig gitconfig git-config npmrc desktop systemd reg",
        line: &["#", ";"],
        block: None,
        quotes: "\"'",
        long: &["\"\"\"", "'''"],
        kind: Style::Keys,
        words: "",
    },
    Lang {
        names: "lua luau moonscript moon",
        line: &["--"],
        block: Some(("--[[", "]]")),
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "and break do else elseif end false for function goto if in local nil not or repeat return then true until while",
    },
    Lang {
        names: "r rscript splus",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "break else FALSE for function if in library NA next NULL repeat return TRUE while",
    },
    Lang {
        names: "perl pl perl5 pm raku perl6",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "and die do else elsif eval for foreach if last local my next no not or our package print return sub undef unless until use while",
    },
    Lang {
        names: "haskell hs elm purescript purs idris idr agda dhall",
        line: &["--"],
        block: Some(("{-", "-}")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "as case class data default deriving do else exposing forall foreign if import in infix infixl infixr instance let module newtype of port qualified then type where",
    },
    Lang {
        names: "elixir ex exs erlang erl hrl",
        line: &["#", "%"],
        block: None,
        quotes: "\"'",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "after alias and case catch cond def defimpl defmacro defmodule defp defprotocol defstruct do else end false fn for if import in nil not or quote raise receive require rescue true try unless unquote use when with",
    },
    Lang {
        names: "clojure clj cljs cljc edn lisp common-lisp commonlisp cl scheme scm racket rkt elisp emacs-lisp el hy fennel fnl lfe newlisp",
        line: &[";"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "and case cond def defmacro defn defun do else false fn for if lambda let loop nil not ns or recur require set true when",
    },
    Lang {
        names: "ocaml ml mli sml standardml",
        line: &[],
        block: Some(("(*", "*)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "and as begin class do done else end exception false for fun function if in inherit let match method module mutable new object of open private rec sig struct then true try type val when while with yield",
    },
    Lang {
        names: "fsharp fs f# fsi fsx",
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
        names: "graphql gql proto protobuf proto3 thrift prisma",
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
        names: "makefile make mk mak cmake just justfile meson ninja",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "define else endef endif endif export if ifdef ifeq ifndef ifneq include",
    },
    Lang { names: "hcl hcl2 terraform tf tfvars opentofu", line: &["#", "//"], block: C, quotes: "\"", long: &[], kind: Style::Keys, words: "" },
    Lang {
        names: "solidity sol",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "address bool bytes constructor contract else emit enum event external false for function if import interface internal is library mapping memory modifier payable pragma private public pure require return returns revert string struct true uint uint256 using view virtual while",
    },
    Lang {
        names: "fortran f f90 f95 f03 f08 for fortran-free-form",
        line: &["!"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::NoCase,
        words: "allocate call case character contains deallocate do double else elseif end function if implicit in inout integer intent logical module none out parameter precision print program read real return select subroutine then type use while write",
    },
    Lang {
        names: "pascal delphi objectpascal freepascal lazarus pas dpr",
        line: &["//"],
        block: Some(("{", "}")),
        quotes: "'",
        long: &[],
        kind: Style::NoCase,
        words: "and array begin case class const constructor destructor div do downto else end false for function if implementation inherited interface mod nil not object of or procedure program record repeat then to true type unit until uses var while",
    },
    Lang {
        names: "ada adb ads",
        line: &["--"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::NoCase,
        words: "access begin body case constant declare else elsif end exception for function if in is loop new null of others out package procedure protected record return subtype task then type use when while with",
    },
    Lang {
        names: "vb vbnet vb.net visualbasic visual-basic vba vbscript vbs basic freebasic qbasic",
        line: &["'"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::NoCase,
        words: "and as boolean byref byval call case class const dim do each else elseif end exit false for function get if imports in integer is loop me module new next not nothing of or private property public return select set shared string sub then to true until while with",
    },
    Lang {
        names: "matlab octave scilab",
        line: &["%", "//"],
        block: Some(("%{", "%}")),
        quotes: "'\"",
        long: &[],
        kind: Style::Plain,
        words: "break case catch classdef continue else elseif end for function global if otherwise parfor persistent return switch try while",
    },
    Lang {
        names: "julia jl",
        line: &["#"],
        block: Some(("#=", "=#")),
        quotes: "\"",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "abstract baremodule begin break catch const continue do else elseif end export false finally for function global if import in let local macro module mutable nothing primitive quote return struct true try type using where while",
    },
    Lang {
        names: "nim nims nimble",
        line: &["#"],
        block: Some(("#[", "]#")),
        quotes: "\"'",
        long: &["\"\"\""],
        kind: Style::Plain,
        words: "and as break case const continue defer discard distinct div do elif else enum except export finally for from func if import in include iterator let macro method mod nil not object of or proc ref return template try tuple type var when while yield",
    },
    Lang {
        names: "v vlang odin hare c3 carbon jai gleam qsharp q# typst typ dot graphviz gv cue jsonnet libsonnet",
        line: &["//"],
        block: C,
        quotes: "\"'",
        long: &["`"],
        kind: Style::Plain,
        words: "as break case const continue defer digraph edge else enum false fn for func graph if import in interface let local match module mut node operation proc pub return strict struct subgraph switch true type union use var when while",
    },
    Lang { names: "prolog logtalk lgt mercury", line: &["%"], block: C, quotes: "\"'", long: &[], kind: Style::Plain, words: "is not true fail" },
    Lang {
        names: "cobol cob cbl cpy",
        line: &["*>"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::NoCase,
        words: "accept add call compute data display divide division else end-if environment evaluate exit file identification if move multiply perform procedure program-id section stop subtract until varying when working-storage",
    },
    Lang {
        names: "asm assembly nasm masm x86asm armasm gas riscv mips llvm",
        line: &[";"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::NoCase,
        words: "add and b bl bx call cmp db dd dec div dq dw equ extern global inc int je jmp jne jnz jz ldr lea mov mul nop not or pop push ret section shl shr str sub syscall xor",
    },
    Lang {
        names: "wasm wat webassembly",
        line: &[";;"],
        block: Some(("(;", ";)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "block br call else end export f32 f64 func global i32 i64 if import local loop memory module param result table",
    },
    Lang {
        names: "verilog systemverilog sv svh vh",
        line: &["//"],
        block: C,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "always assign begin case default else end endcase endfunction endmodule for function generate if initial inout input integer localparam logic module negedge output parameter posedge reg wire",
    },
    Lang {
        names: "vhdl vhd",
        line: &["--"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::NoCase,
        words: "architecture begin case component constant else elsif end entity generic if in is library map of others out port process signal then type use variable when",
    },
    Lang {
        names: "tcl tk",
        line: &["#"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "catch else elseif expr for foreach global if namespace proc puts return set switch upvar while",
    },
    Lang {
        names: "awk gawk mawk nawk",
        line: &["#"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "BEGIN END break continue delete do else exit for function getline if in next print printf return while",
    },
    Lang { names: "tex latex context bibtex bib sty", line: &["%"], block: None, quotes: "", long: &[], kind: Style::Plain, words: "" },
    Lang { names: "markdown md mkd rmd rmarkdown quarto qmd", line: &[], block: Some(("<!--", "-->")), quotes: "", long: &[], kind: Style::Plain, words: "" },
    Lang { names: "rst restructuredtext asciidoc adoc", line: &["..", "//"], block: None, quotes: "", long: &[], kind: Style::Plain, words: "" },
    Lang { names: "text txt plaintext plain csv tsv", line: &[], block: None, quotes: "", long: &[], kind: Style::Plain, words: "" },
    Lang {
        names: "vim vimscript viml vimrc",
        line: &["\""],
        block: None,
        quotes: "'",
        long: &[],
        kind: Style::Plain,
        words: "augroup autocmd call command else elseif endfor endfunction endif endwhile for function if let map nnoremap noremap return set while",
    },
    Lang {
        names: "autohotkey ahk",
        line: &[";"],
        block: C,
        quotes: "\"",
        long: &[],
        kind: Style::NoCase,
        words: "break continue else for global if local loop msgbox return run send sleep static while",
    },
    Lang {
        names: "batch bat cmd dosbatch winbatch",
        line: &["::", "REM ", "rem "],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::NoCase,
        words: "call cd echo else endlocal exit for goto if in not set setlocal shift",
    },
    Lang {
        names: "applescript osascript",
        line: &["--", "#"],
        block: Some(("(*", "*)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "else end false if of on property repeat return script set tell then to true",
    },
    Lang { names: "smalltalk st squeak pharo", line: &[], block: Some(("\"", "\"")), quotes: "'", long: &[], kind: Style::Plain, words: "false nil self super thisContext true" },
    Lang {
        names: "coffeescript coffee coffee-script cson livescript",
        line: &["#"],
        block: Some(("###", "###")),
        quotes: "\"'",
        long: &["\"\"\"", "'''"],
        kind: Style::Plain,
        words: "and break by catch class continue else extends false finally for if in is isnt loop new no not null of off on or return super switch then this throw true try unless until when while yes yield",
    },
    Lang {
        names: "mathematica wolfram wl mma",
        line: &[],
        block: Some(("(*", "*)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "Block Do False For If Module Null Return Table True While With",
    },
    Lang {
        names: "nginx nginxconf apacheconf apache htaccess caddyfile caddy haproxy",
        line: &["#"],
        block: None,
        quotes: "\"'",
        long: &[],
        kind: Style::Plain,
        words: "events http if include index listen location proxy_pass return rewrite root server set upstream",
    },
    Lang { names: "http", line: &[], block: None, quotes: "", long: &[], kind: Style::Keys, words: "" },
    Lang {
        names: "gherkin cucumber feature",
        line: &["#"],
        block: None,
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "And Background But Examples Feature Given Outline Rule Scenario Then When",
    },
    Lang { names: "puppet pp", line: &["#"], block: C, quotes: "\"'", long: &[], kind: Style::Plain, words: "case class default define else elsif if include inherits node unless" },
    Lang { names: "jq", line: &["#"], block: None, quotes: "\"", long: &[], kind: Style::Plain, words: "and as catch def elif else end foreach if import include label not or reduce then try" },
    Lang { names: "rego", line: &["#"], block: None, quotes: "\"`", long: &[], kind: Style::Plain, words: "contains default else every if import in not package some" },
    Lang {
        names: "lean lean4",
        line: &["--"],
        block: Some(("/-", "-/")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "def do else end example fun if import inductive let match namespace open structure theorem then variable where with",
    },
    Lang {
        names: "coq rocq gallina",
        line: &[],
        block: Some(("(*", "*)")),
        quotes: "\"",
        long: &[],
        kind: Style::Plain,
        words: "Definition Fixpoint Inductive Lemma Proof Qed Theorem end exists forall fun match with",
    },
    Lang { names: "forth fth 4th", line: &["\\"], block: Some(("( ", ")")), quotes: "\"", long: &[], kind: Style::NoCase, words: "" },
    Lang { names: "plantuml puml", line: &["'"], block: Some(("/'", "'/")), quotes: "\"", long: &[], kind: Style::Plain, words: "" },
    Lang { names: "diff patch udiff gitdiff", line: &[], block: None, quotes: "", long: &[], kind: Style::Diff, words: "" },
];

/// Digits in the number of the last line of a block of `lines`.
pub fn digits(lines: usize) -> usize {
    lines.max(1).ilog10() as usize + 1
}

/// Size of line numbers, in the size of the text.
pub const NUMBER_SIZE: f64 = 0.7;

/// Width, in the size of the text, of the column the line numbers of a block
/// with numbers of `digits` digits are drawn in, gap included. A monospaced
/// digit is about 0.6 of its size wide.
pub fn gutter(digits: usize) -> f64 {
    digits.max(1) as f64 * 0.6 * NUMBER_SIZE + 0.8
}

/// Mark beside a wrapped continuation of a numbered line. Drawn only, never copied.
pub const WRAP: &str = "↳";

/// What is drawn beside visual row `visual` of a numbered code line.
/// The number is only on the first row; each later row gets the wrap mark, so
/// a continuation does not look like a missing number.
pub fn gutter_text(number: usize, visual: usize) -> String {
    if visual == 0 { number.to_string() } else { WRAP.to_string() }
}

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
        assert_eq!(show("fortran", "x = 'a' ! note"), "s'a'|c! note");
        assert_eq!(show("vb", "Dim s As String ' note"), "wDim|wAs|wString|c' note");
        assert_eq!(show("julia", "#= a\nb =# end"), "c#= a\ncb =#|wend");
        assert_eq!(show("vim", "let x = 'a' \" note"), "wlet|s'a'|c\" note");
        assert_eq!(show("wat", "(func ;; x"), "wfunc|c;; x");
        assert_eq!(show("text", "a // b 'c'"), "");
    }

    #[test]
    fn ocaml_and_fsharp_comments() {
        for name in ["ocaml", "ml", "mli", "sml", "standardml"] {
            assert_eq!(show(name, "let x = 1 (* note *)"), "wlet|c(* note *)", "{name}");
            assert_eq!(show(name, "let x = 1 // not a comment"), "wlet", "{name}");
        }
        for name in ["fsharp", "fs", "f#", "fsi", "fsx"] {
            assert_eq!(show(name, "let x = 1 // note"), "wlet|c// note", "{name}");
            assert_eq!(show(name, "let x = 1 (* note *)"), "wlet|c(* note *)", "{name}");
        }
    }

    /// The names GitHub's own highlighter accepts after the backticks, one or
    /// more for each language.
    const GITHUB: &str = "actionscript ada agda apacheconf apex applescript arduino asciidoc asm assembly autohotkey awk ballerina bash basic batch bibtex blade c c# c++ cairo carbon chapel clojure cmake cobol coffeescript common-lisp console coq cpp crystal cs csharp css csv cuda cue d dart delphi dhall diff django docker dockerfile dot ebuild edn elisp elixir elm emacs-lisp erb erlang f# fennel fish fortran fsharp gdscript gherkin gitconfig gleam glsl go golang gradle graphql groovy handlebars haskell haxe hcl hlsl html http idris ini java javascript jinja jq jl json json5 jsonc jsonnet jsx julia kotlin latex lean less liquid lisp llvm lua makefile markdown matlab meson mojo moonscript nasm nginx nim nix nushell objc objective-c ocaml octave odin pascal perl php plaintext plantuml postcss powershell prisma processing prolog proto protobuf ps1 puppet purescript python r racket raku razor rego restructuredtext rst ruby rust sass scala scheme scss sh shell smalltalk sml solidity sql sqlite starlark stylus svelte svg swift systemverilog tcl terraform tex text toml tsx twig typescript typst v vala vb vbnet verilog vhdl vim vue wasm wat wgsl wolfram xml yaml zig zsh";

    #[test]
    fn languages_github_names() {
        let names: Vec<&str> = GITHUB.split(' ').collect();
        let missing: Vec<&&str> = names.iter().filter(|n| lang(n).is_none()).collect();
        assert!(missing.is_empty(), "{missing:?}");
        let all: Vec<&str> = LANGS.iter().flat_map(|l| l.names.split(' ')).collect();
        let mut seen = all.clone();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), all.len(), "a name belongs to one language only");
        assert!(lang("{.Rust}").is_some() && lang("C#").is_some() && lang("Objective-C++").is_some());
    }

    #[test]
    fn gutter_fits_the_numbers() {
        assert_eq!((digits(0), digits(1), digits(9), digits(10), digits(999), digits(1000)), (1, 1, 1, 2, 3, 4));
        assert!(gutter(1) < gutter(2) && gutter(3) < gutter(4));
        // Wide enough for the digits, with room between them and the code.
        assert!(gutter(3) > 3.0 * 0.6 * NUMBER_SIZE + 0.5);
    }

    #[test]
    fn a_wrapped_numbered_line_keeps_its_number_on_the_first_row() {
        // The number is only beside the first visual row of that source line.
        assert_eq!(gutter_text(1, 0), "1");
        assert_eq!(gutter_text(12, 0), "12");
        // Each continuation is marked, and the mark is not a number, so a wrap
        // does not look like a missing number.
        let wrap = gutter_text(1, 1);
        assert_eq!(wrap, "↳");
        assert_ne!(wrap, "1");
        assert!(!wrap.chars().any(|c| c.is_ascii_digit()));
        assert_eq!(gutter_text(1, 2), wrap);
        assert_eq!(gutter_text(12, 1), wrap);
    }
}

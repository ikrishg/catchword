//! Which encoding a file's bytes are in, and its text to bytes and back.
//!
//! A file is edited in an encoding only when the text it decodes to encodes
//! back to exactly the same bytes, so a save never changes a letter that was
//! not edited. Otherwise it is not taken as that encoding at all.

use encoding_rs::{BIG5, EUC_KR, EncoderResult, GB18030, SHIFT_JIS, WINDOWS_1252};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
    Windows1252,
    ShiftJis,
    Gb18030,
    Big5,
    EucKr,
}

pub const ALL: [Encoding; 8] = [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Windows1252, Encoding::ShiftJis, Encoding::Gb18030, Encoding::Big5, Encoding::EucKr];

impl Encoding {
    pub fn name(self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf16Le => "UTF-16 Little Endian",
            Encoding::Utf16Be => "UTF-16 Big Endian",
            Encoding::Windows1252 => "Western (Windows-1252)",
            Encoding::ShiftJis => "Japanese (Shift JIS)",
            Encoding::Gb18030 => "Simplified Chinese (GB18030)",
            Encoding::Big5 => "Traditional Chinese (Big5)",
            Encoding::EucKr => "Korean (EUC-KR)",
        }
    }

    pub fn from_name(n: &str) -> Option<Encoding> {
        ALL.into_iter().find(|e| e.name() == n)
    }

    /// The byte order mark that can start a file in this encoding.
    fn bom(self) -> &'static [u8] {
        match self {
            Encoding::Utf8 => b"\xEF\xBB\xBF",
            Encoding::Utf16Le => b"\xFF\xFE",
            Encoding::Utf16Be => b"\xFE\xFF",
            _ => b"",
        }
    }

    fn legacy(self) -> Option<&'static encoding_rs::Encoding> {
        match self {
            Encoding::Windows1252 => Some(WINDOWS_1252),
            Encoding::ShiftJis => Some(SHIFT_JIS),
            Encoding::Gb18030 => Some(GB18030),
            Encoding::Big5 => Some(BIG5),
            Encoding::EucKr => Some(EUC_KR),
            _ => None,
        }
    }
}

/// An encoding, and whether the file starts with a byte order mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Form {
    pub enc: Encoding,
    pub bom: bool,
}

impl Form {
    pub const UTF8: Form = Form { enc: Encoding::Utf8, bom: false };

    /// The encoding, with the mark if these bytes have it.
    pub fn of(enc: Encoding, bytes: &[u8]) -> Form {
        let m = enc.bom();
        Form { enc, bom: !m.is_empty() && bytes.starts_with(m) }
    }

    /// How many bytes of the file come before the text.
    pub fn head(self) -> usize {
        if self.bom { self.enc.bom().len() } else { 0 }
    }

    pub fn is_utf8(self) -> bool {
        self.enc == Encoding::Utf8
    }

    /// True when these bytes are text in this encoding that would be written back the same.
    pub fn holds(self, bytes: &[u8]) -> bool {
        let Some(body) = bytes.strip_prefix(&self.enc.bom()[..self.head()]) else { return false };
        match self.enc {
            Encoding::Utf8 => std::str::from_utf8(body).is_ok(),
            _ => self.decode(bytes).is_some(),
        }
    }

    /// The text in these bytes, only if writing it back gives the same bytes.
    pub fn decode(self, bytes: &[u8]) -> Option<String> {
        let body = bytes.strip_prefix(&self.enc.bom()[..self.head()])?;
        let text = match self.enc {
            Encoding::Utf8 => return std::str::from_utf8(body).ok().map(str::to_owned),
            Encoding::Utf16Le | Encoding::Utf16Be => {
                if !body.len().is_multiple_of(2) {
                    return None;
                }
                let be = self.enc == Encoding::Utf16Be;
                let units = body.as_chunks::<2>().0.iter().map(|&c| if be { u16::from_be_bytes(c) } else { u16::from_le_bytes(c) });
                // Strict decoding of UTF-16 always writes back the same.
                return char::decode_utf16(units).collect::<Result<String, _>>().ok();
            }
            _ => self.enc.legacy()?.decode_without_bom_handling_and_without_replacement(body)?.into_owned(),
        };
        (self.encode(&text).ok()? == bytes).then_some(text)
    }

    /// The bytes for this text, or the first letter the encoding can't hold.
    pub fn encode(self, text: &str) -> Result<Vec<u8>, char> {
        let mut out = self.enc.bom()[..self.head()].to_vec();
        match self.enc {
            Encoding::Utf8 => out.extend_from_slice(text.as_bytes()),
            Encoding::Utf16Le => text.encode_utf16().for_each(|u| out.extend_from_slice(&u.to_le_bytes())),
            Encoding::Utf16Be => text.encode_utf16().for_each(|u| out.extend_from_slice(&u.to_be_bytes())),
            _ => {
                let mut e = self.enc.legacy().expect("a legacy encoding").new_encoder();
                let start = out.len();
                let room = e.max_buffer_length_from_utf8_without_replacement(text.len()).ok_or('\u{FFFD}')?;
                out.resize(start + room, 0);
                let (r, _, wrote) = e.encode_from_utf8_without_replacement(text, &mut out[start..], true);
                match r {
                    EncoderResult::InputEmpty => out.truncate(start + wrote),
                    EncoderResult::Unmappable(c) => return Err(c),
                    EncoderResult::OutputFull => unreachable!("room was asked for"),
                }
            }
        }
        Ok(out)
    }
}

/// The encoding these bytes are most likely in; `None` when none of them
/// reads them as text that would be written back the same.
pub fn sniff(bytes: &[u8]) -> Option<Form> {
    for e in [Encoding::Utf8, Encoding::Utf16Le, Encoding::Utf16Be] {
        if bytes.starts_with(e.bom()) {
            let f = Form { enc: e, bom: true };
            return f.holds(bytes).then_some(f);
        }
    }
    // The guess is made from the start of the file, and the whole file is
    // then held to it. UTF-16 without a mark is looked for before UTF-8:
    // English in UTF-16 is valid UTF-8 with a zero beside every letter.
    let sample = &bytes[..bytes.len().min(SAMPLE)];
    if let Some(e) = utf16_without_mark(&sample[..sample.len() & !1]) {
        let f = Form { enc: e, bom: false };
        if f.holds(bytes) {
            return Some(f);
        }
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Some(Form::UTF8);
    }
    // Other files with a zero byte are not text.
    if memchr::memchr(0, bytes).is_some() {
        return None;
    }
    // A line break is never part of a letter in these encodings, so the
    // sample ends after one. With no line break, it is cut back to a letter
    // so a split Shift JIS character cannot drop that encoding.
    let sample = if sample.len() < bytes.len() { memchr::memrchr(b'\n', sample).map_or(sample, |i| &sample[..=i]) } else { sample };
    let mut ranked: Vec<(i64, Encoding)> = [Encoding::Windows1252, Encoding::ShiftJis, Encoding::EucKr, Encoding::Gb18030, Encoding::Big5]
        .into_iter()
        .filter_map(|e| {
            let f = Form { enc: e, bom: false };
            let piece = readable_prefix(f, sample)?;
            f.decode(piece).map(|t| (score(e, &t), e))
        })
        .collect();
    // Best first; the first of equal scores wins.
    ranked.sort_by_key(|&(s, _)| std::cmp::Reverse(s));
    for (_, e) in ranked {
        let f = Form { enc: e, bom: false };
        if f.holds(bytes) {
            return Some(f);
        }
        // A letter cut off at the end is not another encoding: opening it as
        // Windows-1252 would mix encodings on the next save.
        if readable_prefix(f, bytes).is_some_and(|p| p.len() < bytes.len()) {
            return None;
        }
    }
    None
}

/// The encoding these bytes are most likely in, and their text; `None` when
/// none of them reads them as text that would be written back the same.
pub fn detect(bytes: &[u8]) -> Option<(Form, String)> {
    let f = sniff(bytes)?;
    f.decode(bytes).map(|t| (f, t))
}

/// The bytes if they decode, or the longest prefix that does after a letter
/// cut off at the end (at most three bytes, as GB18030 letters are four).
fn readable_prefix(f: Form, bytes: &[u8]) -> Option<&[u8]> {
    if f.decode(bytes).is_some() {
        return Some(bytes);
    }
    (1..=3).find_map(|n| bytes.len().checked_sub(n).map(|i| &bytes[..i]).filter(|p| f.decode(p).is_some()))
}

/// How much of a file the guess of its encoding is made from.
const SAMPLE: usize = 64 << 10;

/// Text in UTF-16 without a mark has a zero byte in every other place, beside
/// letters that ASCII has.
fn utf16_without_mark(b: &[u8]) -> Option<Encoding> {
    if b.len() < 2 || !b.len().is_multiple_of(2) {
        return None;
    }
    let zeros = |odd: usize| b.iter().skip(odd).step_by(2).filter(|&&x| x == 0).count();
    let (even, odd) = (zeros(0), zeros(1));
    let half = b.len() / 2;
    if odd * 3 >= half && even * 10 <= odd {
        Some(Encoding::Utf16Le)
    } else if even * 3 >= half && odd * 10 <= even {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

const SIMPLIFIED: &str = "这们说来对时会为国过还没么样个发后学经现进动开问关长东车门见";
const TRADITIONAL: &str = "這們說來對時會為國過還沒麼樣個發後學經現進動開問關長東車門見";

/// How much the text reads like something written in that encoding. Only
/// letters outside ASCII count, as ASCII is the same in all of them.
fn score(e: Encoding, t: &str) -> i64 {
    let chars: Vec<char> = t.chars().collect();
    let wide = |c: char| !c.is_ascii();
    let mut s = 0i64;
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii() {
            continue;
        }
        // Letters of a script written in two bytes come in runs; an odd byte
        // read as one stands between ASCII letters.
        let run = i > 0 && wide(chars[i - 1]) || chars.get(i + 1).is_some_and(|&n| wide(n));
        let u = c as u32;
        let kana = (0x3040..=0x30FF).contains(&u);
        let hangul = (0xAC00..=0xD7A3).contains(&u);
        let han = (0x4E00..=0x9FFF).contains(&u);
        let mark = (0x3000..=0x303F).contains(&u) || (0xFF01..=0xFF5E).contains(&u);
        let latin = matches!(u, 0xC0..=0xFF | 0x152 | 0x153 | 0x160 | 0x161 | 0x17D | 0x17E | 0x178) && c != '×' && c != '÷';
        let typo = "’‘“”–—…€•«»°§©®™£¥¡¿·".contains(c);
        let bad = (0x80..=0x9F).contains(&u) || (0xE000..=0xF8FF).contains(&u);
        s += match e {
            _ if bad => -6,
            Encoding::Windows1252 if latin || typo => {
                if run {
                    0
                } else {
                    2
                }
            }
            Encoding::Windows1252 => -2,
            Encoding::ShiftJis if kana => 4,
            Encoding::EucKr if hangul => 4,
            _ if han || mark => {
                let common = match e {
                    Encoding::Gb18030 if SIMPLIFIED.contains(c) => 3,
                    Encoding::Big5 if TRADITIONAL.contains(c) => 3,
                    _ => 0,
                };
                common + if run { 3 } else { 0 }
            }
            // Half-width katakana is what Latin letters read as in Shift JIS.
            Encoding::ShiftJis if (0xFF61..=0xFF9F).contains(&u) => -2,
            _ => -2,
        };
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(b: &[u8]) -> Option<Form> {
        detect(b).map(|d| d.0)
    }

    fn bytes(e: Encoding, t: &str) -> Vec<u8> {
        Form { enc: e, bom: false }.encode(t).unwrap()
    }

    const SAMPLES: &[(Encoding, &str)] = &[
        (Encoding::Windows1252, "# Café\n\nCrème brûlée, naïve “quotes” — and 5 €.\n"),
        (Encoding::ShiftJis, "# 日本語\n\nこれは日本語のテキストです。カタカナも。\n"),
        (Encoding::EucKr, "# 한국어\n\n이것은 한국어 텍스트입니다.\n"),
        (Encoding::Gb18030, "# 中文\n\n这是中文的文本，我们说的话还没有完。\n"),
        (Encoding::Big5, "# 中文\n\n這是中文的文本，我們說的話還沒有完。\n"),
    ];

    #[test]
    fn each_encoding_is_found_and_written_back_the_same() {
        for &(e, t) in SAMPLES {
            let b = bytes(e, t);
            assert!(std::str::from_utf8(&b).is_err(), "{e:?} sample is not UTF-8");
            let f = form(&b).unwrap_or_else(|| panic!("{e:?} not found"));
            assert_eq!(f.enc, e, "{t}");
            let text = f.decode(&b).unwrap();
            assert_eq!(text, t);
            assert_eq!(f.encode(&text).unwrap(), b);
        }
    }

    #[test]
    fn utf16_with_and_without_a_mark() {
        for t in ["hello world\n", "# Notes\n\nnaïve 日本 👩🏽‍💻\r\n"] {
            for (e, bom) in [(Encoding::Utf16Le, true), (Encoding::Utf16Be, true), (Encoding::Utf16Le, false), (Encoding::Utf16Be, false)] {
                let f = Form { enc: e, bom };
                let b = f.encode(t).unwrap();
                assert_eq!(form(&b), Some(f), "{t:?} {e:?} bom={bom}");
                assert_eq!(f.decode(&b).as_deref(), Some(t));
            }
        }
        // Half a letter, or half a pair, is not text.
        assert_eq!(Form { enc: Encoding::Utf16Le, bom: false }.decode(b"a\0b"), None);
        assert_eq!(Form { enc: Encoding::Utf16Le, bom: false }.decode(&[0x3D, 0xD8, b'a', 0]), None);
    }

    #[test]
    fn utf8_and_its_mark_are_as_before() {
        assert_eq!(form(b"plain\n"), Some(Form::UTF8));
        assert_eq!(form(b""), Some(Form::UTF8));
        let f = form(b"\xEF\xBB\xBF# x").unwrap();
        assert_eq!(f, Form { enc: Encoding::Utf8, bom: true });
        assert_eq!(f.decode(b"\xEF\xBB\xBF# x").as_deref(), Some("# x"));
        assert_eq!(f.encode("# y").unwrap(), b"\xEF\xBB\xBF# y");
        // A UTF-8 mark on bytes that aren't UTF-8 isn't taken as anything else.
        assert_eq!(form(b"\xEF\xBB\xBF\xFF"), None);
    }

    #[test]
    fn a_letter_the_encoding_cant_hold_is_named() {
        let f = Form { enc: Encoding::Windows1252, bom: false };
        assert_eq!(f.encode("Café 日本"), Err('日'));
        assert_eq!(Form { enc: Encoding::ShiftJis, bom: false }.encode("ok 한"), Err('한'));
        assert_eq!(Form { enc: Encoding::EucKr, bom: false }.encode("ok 👩"), Err('👩'));
        // UTF-8 and UTF-16 hold every letter.
        assert!(Form::UTF8.encode("👩🏽‍💻").is_ok());
        assert!(Form { enc: Encoding::Utf16Be, bom: true }.encode("👩🏽‍💻").is_ok());
    }

    #[test]
    fn bytes_that_would_not_come_back_the_same_are_refused() {
        // In Shift JIS, ED 40 is a letter that is written back as FA 5C.
        let f = Form { enc: Encoding::ShiftJis, bom: false };
        let b = b"a \xED\x40 b";
        assert_eq!(f.decode(b), None);
        assert_ne!(form(b).map(|f| f.enc), Some(Encoding::ShiftJis));
    }

    #[test]
    fn binary_and_broken_files_are_not_text() {
        assert_eq!(form(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\xff\xfe"), None);
        assert_eq!(form(&[0u8, 0xFF, 0x00, 0x01, 0x80]), None);
    }

    #[test]
    fn a_long_file_is_guessed_from_its_start_and_held_to_it_whole() {
        let line = "これは日本語のテキストです。カタカナも漢字も。\n";
        let b = bytes(Encoding::ShiftJis, &line.repeat(2_000_000 / line.len()));
        assert!(b.len() > 4 * SAMPLE);
        let t = std::time::Instant::now();
        assert_eq!(form(&b), Some(Form { enc: Encoding::ShiftJis, bom: false }));
        eprintln!("{} bytes of Shift JIS in {:?}", b.len(), t.elapsed());
        // A Korean letter far past the sample: Shift JIS can't read the
        // whole, so the next guess that can is used.
        let mut b = bytes(Encoding::EucKr, &"abc\n".repeat(SAMPLE));
        b.extend(bytes(Encoding::EucKr, "한국어\n"));
        assert!(matches!(form(&b), Some(f) if f.decode(&b).is_some()));
    }

    #[test]
    fn a_sample_with_no_line_break_is_cut_on_a_letter() {
        // An odd ASCII prefix so the 64 KB cut splits a two-byte letter.
        let t = format!("a{}", "日本語".repeat(20_000));
        assert!(!t.contains('\n'));
        let b = bytes(Encoding::ShiftJis, &t);
        assert!(b.len() > SAMPLE);
        assert_eq!(SAMPLE % 2, 0);
        assert_eq!(form(&b), Some(Form { enc: Encoding::ShiftJis, bom: false }));
    }

    #[test]
    fn a_shift_jis_file_cut_off_mid_letter_is_not_windows_1252() {
        let mut b = bytes(Encoding::ShiftJis, "日本語のテキストです。\n");
        b.push(0x82);
        assert!(Form { enc: Encoding::Windows1252, bom: false }.decode(&b).is_some());
        assert_eq!(form(&b), None);
        // A Western file that ends with Œ is still Windows-1252.
        assert_eq!(form(b"Hello \x8C").map(|f| f.enc), Some(Encoding::Windows1252));
    }

    #[test]
    fn names_go_both_ways() {
        for e in ALL {
            assert_eq!(Encoding::from_name(e.name()), Some(e));
        }
        assert_eq!(Encoding::from_name("Klingon"), None);
    }
}

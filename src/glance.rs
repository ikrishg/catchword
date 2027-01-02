//! What Quick Look shows of a file: its text, read the way Catchword opens it,
//! and no more than can be laid out while Finder waits.

use crate::encoding::detect;

/// The text of a file's bytes, in the encoding Catchword would open it in,
/// and whether it was cut short. A cut falls after a line break when one is
/// near, and never inside a letter.
pub fn text(bytes: &[u8], most: usize) -> (String, bool) {
    let mut t = match detect(bytes) {
        Some((_, t)) => t,
        None => String::from_utf8_lossy(bytes).into_owned(),
    };
    if let Some(b) = t.strip_prefix('\u{feff}') {
        t = b.to_owned();
    }
    if t.len() <= most {
        return (t, false);
    }
    let mut end = most;
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    // Back to the last line break, unless that would leave little.
    if let Some(i) = t[..end].rfind('\n').filter(|&i| i >= end / 2) {
        end = i + 1;
    }
    t.truncate(end);
    (t, true)
}

/// What is added to a text that was cut short.
pub const CUT: &str = "\n\n---\n\n*The rest of this file is not shown here. Open it in Catchword to read it all.*\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_text_is_whole() {
        assert_eq!(text(b"# Hi\n\nThere.\n", 100), ("# Hi\n\nThere.\n".to_owned(), false));
    }

    #[test]
    fn long_text_ends_after_a_line() {
        let (t, cut) = text(b"one\ntwo\nthree\nfour\n", 12);
        assert!(cut);
        assert_eq!(t, "one\ntwo\n");
    }

    #[test]
    fn a_cut_never_splits_a_letter() {
        let s = "é".repeat(20);
        let (t, cut) = text(s.as_bytes(), 7);
        assert!(cut);
        assert_eq!(t, "ééé");
    }

    #[test]
    fn one_long_line_is_cut_where_it_must_be() {
        let (t, cut) = text(b"a\nbbbbbbbbbbbbbbbbbbbb", 10);
        assert!(cut);
        assert_eq!(t, "a\nbbbbbbbb");
    }

    #[test]
    fn other_encodings_are_read_as_catchword_reads_them() {
        // "Café" in Windows-1252.
        assert_eq!(text(b"Caf\xe9\n", 100).0, "Café\n");
        // UTF-16 with its mark.
        assert_eq!(text(b"\xff\xfeH\0i\0", 100).0, "Hi");
    }

    #[test]
    fn the_mark_at_the_start_is_not_shown() {
        assert_eq!(text(b"\xef\xbb\xbf# Hi\n", 100).0, "# Hi\n");
    }

    #[test]
    fn bytes_that_are_not_text_still_show_something() {
        let (t, _) = text(b"a\0b\xff", 100);
        assert!(t.starts_with('a'));
    }
}

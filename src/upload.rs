//! A command the person names to put a picture on the web. None is set at
//! first, and nothing is sent until one is. It is run as a program and its
//! words, with the picture's path added as one more word: no shell reads the
//! names, so nothing in a file name is ever run.

/// The words of a command, as a shell would split them, without anything it
/// would run or fill in: `'..'` and `".."` keep spaces, and a backslash keeps
/// the next letter.
pub fn split(command: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut started = false;
    let mut chars = command.chars();
    while let Some(c) = chars.next() {
        match c {
            '\'' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(c) => word.push(c),
                        None => return Err("A quote ' is not closed.".into()),
                    }
                }
            }
            '"' => {
                started = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(c @ ('"' | '\\')) => word.push(c),
                            Some(c) => {
                                word.push('\\');
                                word.push(c);
                            }
                            None => return Err("A quote \" is not closed.".into()),
                        },
                        Some(c) => word.push(c),
                        None => return Err("A quote \" is not closed.".into()),
                    }
                }
            }
            '\\' => {
                started = true;
                word.extend(chars.next());
            }
            c if c.is_whitespace() => {
                if std::mem::take(&mut started) {
                    words.push(std::mem::take(&mut word));
                }
            }
            c => {
                started = true;
                word.push(c);
            }
        }
    }
    if started {
        words.push(word);
    }
    if words.is_empty() {
        return Err("No command is named.".into());
    }
    Ok(words)
}

/// The words as they would be typed, to show the person what will run.
pub fn shown(words: &[String]) -> String {
    let plain = |w: &str| !w.is_empty() && w.chars().all(|c| c.is_alphanumeric() || "-_./:=@%+,".contains(c));
    words.iter().map(|w| if plain(w) { w.clone() } else { format!("'{}'", w.replace('\'', "'\\''")) }).collect::<Vec<_>>().join(" ")
}

/// The address a command printed for the picture: its last line that is not
/// empty, if that is one web address and nothing else.
pub fn address(printed: &str) -> Option<String> {
    let last = printed.lines().map(str::trim).rfind(|l| !l.is_empty())?;
    let ok = last.get(..8).is_some_and(|s| s.eq_ignore_ascii_case("https://")) && last.len() > 8 && !last.contains(char::is_whitespace);
    ok.then(|| last.to_owned())
}

/// An address as it is written in a link: the few marks that would end one
/// are written as `%` and a number.
pub fn for_link(address: &str) -> String {
    address.replace(' ', "%20").replace('(', "%28").replace(')', "%29").replace('<', "%3C").replace('>', "%3E").replace('"', "%22")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_split_into_words_and_nothing_is_run() {
        assert_eq!(split("up --to 'my site' \"a \\\"b\\\"\" c\\ d").unwrap(), ["up", "--to", "my site", "a \"b\"", "c d"]);
        // What a shell would fill in or run stays as it is written.
        assert_eq!(split("echo $HOME `id` $(id) ; rm *").unwrap(), ["echo", "$HOME", "`id`", "$(id)", ";", "rm", "*"]);
        assert_eq!(split("x ''").unwrap(), ["x", ""]);
        assert!(split("  ").is_err());
        assert!(split("x 'open").is_err());
    }

    #[test]
    fn the_command_is_shown_as_it_would_be_typed() {
        let w: Vec<String> = ["/usr/local/bin/up", "--to", "my site", "it's.png"].map(String::from).into();
        assert_eq!(shown(&w), "/usr/local/bin/up --to 'my site' 'it'\\''s.png'");
        assert_eq!(split(&shown(&w)).unwrap(), w);
    }

    #[test]
    fn only_a_web_address_on_the_last_line_is_taken() {
        assert_eq!(address("Uploading…\nhttps://img.example/a.png\n\n").as_deref(), Some("https://img.example/a.png"));
        assert_eq!(address("https://a.b/c.png\ndone"), None);
        assert_eq!(address("http://a.b/c.png"), None);
        assert_eq!(address("https://a.b/c d.png"), None);
        assert_eq!(address(""), None);
        assert_eq!(address("file:///etc/passwd"), None);
    }
}

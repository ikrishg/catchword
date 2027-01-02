//! Opening a Markdown file from a web address: which address to fetch, and
//! only after the person agrees.

/// The address to fetch for what was pasted, or why it cannot be opened.
pub fn address(pasted: &str) -> Result<String, String> {
    let s = pasted.trim();
    if s.is_empty() {
        return Err("Paste an address.".into());
    }
    let with = if has_scheme(s) {
        s.to_owned()
    } else if looks_like_host(s) {
        format!("https://{s}")
    } else {
        return Err("That is not a web address.".into());
    };
    let lower = with.to_ascii_lowercase();
    if lower.starts_with("http://") {
        return Err("Only https addresses are fetched.".into());
    }
    if !lower.starts_with("https://") {
        return Err("Only https addresses can be opened.".into());
    }
    let rest = with.split_once("://").map(|(_, r)| r).unwrap_or("");
    if rest.is_empty() || rest.starts_with('/') {
        return Err("That is not a web address.".into());
    }
    Ok(rewrite_github(&with))
}

/// Whether `file` is directly in `dir`, wherever either is reached through a link.
pub fn is_inside(dir: &std::path::Path, file: &std::path::Path) -> bool {
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_owned());
    real(file).parent().is_some_and(|p| p == real(dir))
}

/// The site a fetch goes to, as the ask names it.
pub fn from_where(url: &str) -> &str {
    let a = url.split_once("://").map_or(url, |(_, r)| r);
    a.split(['/', '?', '#']).next().unwrap_or(a)
}

/// The last part of the address, as a file name, or `Note.md`.
pub fn file_name(url: &str) -> String {
    let path = url.split_once("://").map_or(url, |(_, r)| r);
    let path = path.split(['?', '#']).next().unwrap_or(path);
    let path = path.split_once('/').map(|(_, p)| p).unwrap_or("");
    let last = path.rsplit('/').find(|s| !s.is_empty()).unwrap_or("");
    let last = percent_decode(last);
    let last = last.trim();
    if last.is_empty() || last == "." || last == ".." {
        return "Note.md".into();
    }
    let name: String = last.chars().map(|c| if c == '/' || c == ':' { '-' } else { c }).collect();
    if crate::find::is_markdown(std::path::Path::new(&name)) { name } else { format!("{name}.md") }
}

/// Fetches only when the person agreed. `get` is not called otherwise.
pub fn fetch_if_agreed<E>(agreed: bool, url: &str, get: impl FnOnce(&str) -> Result<Vec<u8>, E>) -> Result<Option<Vec<u8>>, E> {
    if !agreed {
        return Ok(None);
    }
    get(url).map(Some)
}

fn has_scheme(s: &str) -> bool {
    let Some((scheme, rest)) = s.split_once(':') else { return false };
    !scheme.is_empty() && scheme.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) && rest.starts_with("//")
}

fn looks_like_host(s: &str) -> bool {
    let host = s.split(['/', '?', '#']).next().unwrap_or(s);
    host.contains('.') && !host.contains(' ') && !host.starts_with('.')
}

fn rewrite_github(url: &str) -> String {
    let Some((scheme, rest)) = url.split_once("://") else { return url.to_owned() };
    let rest = rest.split('#').next().unwrap_or(rest);
    let (hostport, path_query) = rest.split_once('/').unwrap_or((rest, ""));
    let host = hostport.split(':').next().unwrap_or(hostport).to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let path = path_query.split('?').next().unwrap_or(path_query);
    if host == "github.com" {
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 4 && (parts[2] == "blob" || parts[2] == "raw") {
            let owner = parts[0];
            let repo = parts[1];
            let tail = parts[3..].join("/");
            return format!("{scheme}://raw.githubusercontent.com/{owner}/{repo}/{tail}");
        }
    }
    if host == "gist.github.com" {
        let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        if parts.len() >= 2 {
            return format!("{scheme}://gist.githubusercontent.com/{}/{}/raw", parts[0], parts[1]);
        }
    }
    url.split('#').next().unwrap_or(url).to_owned()
}

fn percent_decode(s: &str) -> String {
    crate::link::percent_decode(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_blob_becomes_the_raw_file() {
        assert_eq!(address("https://github.com/ikrishg/catchword/blob/main/README.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
        assert_eq!(address("https://github.com/ikrishg/catchword/blob/main/docs/features.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/docs/features.md");
        assert_eq!(address("https://www.github.com/ikrishg/catchword/blob/main/README.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
        assert_eq!(address("https://github.com/ikrishg/catchword/raw/main/README.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
    }

    #[test]
    fn github_blob_drops_the_page_query_and_heading() {
        assert_eq!(address("https://github.com/ikrishg/catchword/blob/main/README.md?plain=1#install").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
    }

    #[test]
    fn a_raw_github_address_stays() {
        assert_eq!(address("https://raw.githubusercontent.com/ikrishg/catchword/main/README.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
    }

    #[test]
    fn another_https_address_stays() {
        assert_eq!(address("https://example.com/notes.md").unwrap(), "https://example.com/notes.md");
        assert_eq!(address("http://127.0.0.1:9/note.md").unwrap_err(), "Only https addresses are fetched.");
        assert_eq!(address("HTTP://example.com/a.md").unwrap_err(), "Only https addresses are fetched.");
    }

    #[test]
    fn a_github_address_without_a_scheme_gets_https() {
        assert_eq!(address("github.com/ikrishg/catchword/blob/main/README.md").unwrap(), "https://raw.githubusercontent.com/ikrishg/catchword/main/README.md");
    }

    #[test]
    fn what_is_not_the_web_is_refused() {
        for bad in ["", "javascript:alert(1)", "file:///tmp/a.md", "ftp://example.com/a.md", "not an address", "https://"] {
            assert!(address(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_file_keeps_a_markdown_name() {
        assert_eq!(file_name("https://raw.githubusercontent.com/ikrishg/catchword/main/README.md"), "README.md");
        assert_eq!(file_name("https://example.com/notes"), "notes.md");
        assert_eq!(file_name("https://example.com/a%20b.md"), "a b.md");
        assert_eq!(file_name("https://example.com/"), "Note.md");
    }

    #[test]
    fn a_fetched_file_is_known_by_its_folder() {
        let d = std::env::temp_dir().join(format!("catchword-fetched-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("Fetched")).unwrap();
        std::fs::create_dir_all(d.join("Drafts")).unwrap();
        std::fs::write(d.join("Fetched/a.md"), "x").unwrap();
        std::fs::write(d.join("Drafts/a.md"), "x").unwrap();
        assert!(is_inside(&d.join("Fetched"), &d.join("Fetched/a.md")));
        assert!(!is_inside(&d.join("Fetched"), &d.join("Drafts/a.md")));
        assert!(!is_inside(&d.join("Fetched"), &d.join("Fetched")));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_ask_names_the_site() {
        assert_eq!(from_where("https://raw.githubusercontent.com/ikrishg/catchword/main/README.md"), "raw.githubusercontent.com");
        assert_eq!(from_where("http://127.0.0.1:8765/note.md"), "127.0.0.1:8765");
    }

    #[test]
    fn nothing_is_fetched_until_the_person_agrees() {
        let mut hits = 0;
        let got = fetch_if_agreed(false, "https://example.com/a.md", |_| {
            hits += 1;
            Ok::<_, ()>(b"# no".to_vec())
        })
        .unwrap();
        assert!(got.is_none());
        assert_eq!(hits, 0);

        let got = fetch_if_agreed(true, "https://example.com/a.md", |url| {
            hits += 1;
            assert_eq!(url, "https://example.com/a.md");
            Ok::<_, ()>(b"# yes\n".to_vec())
        })
        .unwrap();
        assert_eq!(got.as_deref(), Some(&b"# yes\n"[..]));
        assert_eq!(hits, 1);
    }
}

//! Checks the paths that a commit adds.

use crate::git::Git;
use crate::matcher::Matcher;
use regex_automata::PatternID;
use std::collections::HashSet;

/// Names one directory that may be published although its name matches. It counts as if HEAD had it already.
const ALLOW: &str = "FORBIDDEN_PATTERNS_ALLOW_DIR";

/// Returns the new paths that match, with the group of the match, `added` being a list with a NUL after each path.
pub fn search(added: &[u8], matcher: &mut Matcher) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut found = vec![];
    for path in added.split(|b| *b == 0).filter(|path| !path.is_empty()) {
        if find(path, matcher)?.is_some() {
            found.push(path);
        }
    }
    if found.is_empty() {
        return Ok(vec![]);
    }
    // The name of a directory that HEAD has is published already, so only the part below it is new.
    let mut known = directories_of_head()?;
    if let Some(allowed) = std::env::var_os(ALLOW) {
        let allowed = std::os::unix::ffi::OsStrExt::as_bytes(allowed.as_os_str());
        let allowed = allowed.strip_prefix(b"./").unwrap_or(allowed);
        let allowed = allowed.strip_suffix(b"/").unwrap_or(allowed);
        known.extend(slashes(allowed).map(|at| allowed[..at].to_vec()));
        known.insert(allowed.to_vec());
    }
    let mut blocked = vec![];
    for path in found {
        let new = slashes(path).rev().find(|at| known.contains(&path[..*at])).map_or(path, |at| &path[at + 1..]);
        if let Some(group) = find(new, matcher)? {
            blocked.push((matcher.name(group).to_string(), path.to_vec()));
        }
    }
    Ok(blocked)
}

fn slashes(path: &[u8]) -> impl DoubleEndedIterator<Item = usize> {
    path.iter().enumerate().filter(|(_, b)| **b == b'/').map(|(at, _)| at)
}

/// Each component is searched as a line, so that `^` and `$` stand for its start and end, and the whole path as one line.
fn find(path: &[u8], matcher: &mut Matcher) -> Result<Option<PatternID>, String> {
    for part in path.split(|b| matches!(b, b'/' | b'\n')).chain([path]) {
        let group = matcher.find(part)?;
        if group.is_some() {
            return Ok(group);
        }
    }
    Ok(None)
}

fn directories_of_head() -> Result<HashSet<Vec<u8>>, String> {
    // This fails before the first commit. Whenever it fails, no part of a path is taken for known.
    let (list, code) = Git::start_silent(&["ls-tree", "-r", "-d", "-z", "--name-only", "--full-tree", "HEAD"])?.read()?;
    Ok(if code == Some(0) { list.split(|b| *b == 0).filter(|path| !path.is_empty()).map(<[u8]>::to_vec).collect() } else { HashSet::new() })
}

/// The path as git shows it with `core.quotePath`: in quotes with escapes when it has special characters.
pub fn quoted(path: &[u8]) -> String {
    let mut out = String::new();
    for &b in path {
        match b {
            b'"' | b'\\' => out.extend(['\\', char::from(b)]),
            0x07..=0x0D => out.extend(['\\', char::from(b"abtnvfr"[usize::from(b - 7)])]),
            b' '..=b'~' => out.push(char::from(b)),
            _ => out += &format!("\\{b:03o}"),
        }
    }
    if out.len() == path.len() { out } else { format!("\"{out}\"") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_quoted_as_git_does() {
        assert_eq!(quoted(b"a dir/b"), "a dir/b");
        assert_eq!(quoted("p\u{159}\t\n\r\"\\\u{1}\u{7f}\u{7}".as_bytes()), r#""p\305\231\t\n\r\"\\\001\177\a""#);
    }
}

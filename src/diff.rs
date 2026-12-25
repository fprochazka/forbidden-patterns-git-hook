//! Walks the output of `git diff --unified=0` as it arrives and searches the added lines.

use crate::matcher::{GaveUp, Matcher};
use regex_automata::PatternID;
use std::io::{ErrorKind, Read};

/// A longer line is searched piece by piece and dropped, so that no line has to fit into memory.
pub const BUFFER: usize = 1 << 20;
/// How much of a line a message shows.
const SHOWN: usize = 1000;
/// How many hits are kept. A commit can add millions of lines that all match.
const KEPT: usize = 10_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Hits {
    /// ` (group "<name>") in <file>:<line>: <text>` for each added line that matches.
    pub lines: Vec<Vec<u8>>,
    /// There are more than were kept.
    pub more: bool,
}

struct Walk<'a, 'p> {
    matcher: &'a mut Matcher<'p>,
    /// Lines of the current hunk that are still to come. Only these counts tell a header from content: "++ b/x" added to a
    /// file reads "+++ b/x" in the diff.
    old_left: u64,
    new_left: u64,
    line_number: u64,
    file: Vec<u8>,
    hits: Hits,
}

/// Searches the added lines of the diff. An error means that the diff was not searched to its end.
pub fn search(mut diff: impl Read, matcher: &mut Matcher, buffer: usize) -> Result<Hits, String> {
    let mut walk = Walk { matcher, old_left: 0, new_left: 0, line_number: 1, file: vec![], hits: Hits::default() };
    let mut buffer = vec![0; buffer];
    // buffer[..end] is read and not walked, buffer[..clean] of it is known to hold no newline.
    let (mut end, mut clean) = (0, 0);
    loop {
        let mut start = 0;
        while let Some(n) = memchr::memchr(b'\n', &buffer[clean..end]) {
            walk.whole_line(&buffer[start..clean + n])?;
            start = clean + n + 1;
            clean = start;
        }
        buffer.copy_within(start..end, 0);
        end -= start;
        clean = end;
        if end == buffer.len() {
            end = walk.long_line(&mut diff, &mut buffer)?;
            clean = 0;
            continue;
        }
        let n = read(&mut diff, &mut buffer[end..])?;
        if n == 0 {
            if end > 0 {
                walk.whole_line(&buffer[..end])?;
            }
            break;
        }
        end += n;
    }
    if walk.old_left > 0 || walk.new_left > 0 {
        return Err("it ends inside a hunk".into());
    }
    Ok(walk.hits)
}

fn read(from: &mut impl Read, into: &mut [u8]) -> Result<usize, String> {
    loop {
        match from.read(into) {
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            result => return result.map_err(|e| e.to_string()),
        }
    }
}

impl From<GaveUp> for String {
    fn from(_: GaveUp) -> String {
        "the search for the patterns gave up".into()
    }
}

fn number(text: &[u8]) -> Option<(u64, &[u8])> {
    let digits = text.iter().take_while(|b| b.is_ascii_digit()).count();
    Some((std::str::from_utf8(&text[..digits]).ok()?.parse().ok()?, &text[digits..]))
}

/// The number of a range such as `12` or `12,3`, and its length, which is 1 when it is left out.
fn range(text: &[u8]) -> Option<(u64, u64, &[u8])> {
    let (first, rest) = number(text)?;
    match rest.strip_prefix(b",") {
        Some(rest) => number(rest).map(|(length, rest)| (first, length, rest)),
        None => Some((first, 1, rest)),
    }
}

impl Walk<'_, '_> {
    /// Reads what the line says about the diff, and returns whether it is an added line. `whole` is false for the start of a
    /// line that is longer than the buffer.
    fn is_added(&mut self, line: &[u8], whole: bool) -> Result<bool, String> {
        if self.old_left > 0 || self.new_left > 0 {
            let too_long = || "a hunk is longer than its header says".to_string();
            let (old, new) = match line.first() {
                Some(b'+') => (0, 1),
                Some(b'-') => (1, 0),
                // With diff.suppressBlankEmpty a blank context line has no space.
                Some(b' ') | None => (1, 1),
                Some(b'\\') => (0, 0),
                _ => return Err("a hunk has a line that is neither added, removed nor context".into()),
            };
            self.old_left = self.old_left.checked_sub(old).ok_or_else(too_long)?;
            self.new_left = self.new_left.checked_sub(new).ok_or_else(too_long)?;
            self.line_number += old * new;
            return Ok((old, new) == (0, 1));
        }
        let is_hunk = line.starts_with(b"@@");
        if (is_hunk || line.starts_with(b"+++ ")) && !whole {
            return Err("a header line is too long".into());
        }
        if is_hunk {
            self.hunk(line).ok_or("a hunk header cannot be read")?;
        } else if let Some(name) = line.strip_prefix(b"+++ ") {
            // git puts a tab after a name with a space, and quotes around a name with special characters.
            let name = name.strip_suffix(b"\t").unwrap_or(name);
            self.file = match (name.strip_prefix(b"b/"), name.strip_prefix(b"\"b/")) {
                (Some(name), _) => name.to_vec(),
                (_, Some(name)) => [b"\"", name].concat(),
                _ => name.to_vec(),
            };
        } else {
            // Only an external diff driver prints an added line outside a hunk.
            return Ok(line.starts_with(b"+"));
        }
        Ok(false)
    }

    /// `@@ -12,3 +12,5 @@`
    fn hunk(&mut self, line: &[u8]) -> Option<()> {
        let (_, old, rest) = range(line.strip_prefix(b"@@ -")?)?;
        let (first, new, rest) = range(rest.strip_prefix(b" +")?)?;
        rest.starts_with(b" @@").then(|| (self.old_left, self.new_left, self.line_number) = (old, new, first))
    }

    fn whole_line(&mut self, line: &[u8]) -> Result<(), String> {
        if self.is_added(line, true)? {
            if let Some(group) = self.matcher.find(&line[1..])? {
                self.hit(&line[1..], true, group);
            }
            self.line_number += 1;
        }
        Ok(())
    }

    /// Searches a line that fills the buffer and goes on. Returns how much of the next lines is in the buffer afterwards.
    fn long_line(&mut self, diff: &mut impl Read, buffer: &mut [u8]) -> Result<usize, String> {
        let added = self.is_added(buffer, false)?;
        // Enough of the start for a message, with some room for NUL bytes, which are not shown.
        let head = buffer[1..buffer.len().min(4 * SHOWN)].to_vec();
        let mut search = self.matcher.start()?;
        if added {
            self.matcher.feed(&mut search, &buffer[1..])?;
        }
        let left = loop {
            let n = read(diff, buffer)?;
            let newline = memchr::memchr(b'\n', &buffer[..n]);
            if added {
                self.matcher.feed(&mut search, &buffer[..newline.unwrap_or(n)])?;
            }
            if let Some(at) = newline {
                buffer.copy_within(at + 1..n, 0);
                break n - at - 1;
            }
            if n == 0 {
                break 0;
            }
        };
        if added {
            if let Some(group) = self.matcher.end(search)? {
                self.hit(&head, false, group);
            }
            self.line_number += 1;
        }
        Ok(left)
    }

    fn hit(&mut self, text: &[u8], whole: bool, group: PatternID) {
        if self.hits.lines.len() == KEPT {
            self.hits.more = true;
            return;
        }
        let mut message =
            [format!(" (group {:?}) in ", self.matcher.name(group)).as_bytes(), &self.file, format!(":{}: ", self.line_number).as_bytes()].concat();
        let mut shown = text.iter().copied().filter(|b| *b != 0);
        message.extend(shown.by_ref().take(SHOWN));
        if shown.next().is_some() || !whole {
            message.extend(" […]".as_bytes());
        }
        self.hits.lines.push(message);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::{Patterns, usable};

    fn automaton(file: &[u8]) -> Patterns {
        let patterns = std::str::from_utf8(file).unwrap().lines().map(|line| usable(line).unwrap()).collect();
        Patterns::join(&[("g".to_string(), patterns)]).unwrap()
    }

    fn hits(diff: &[u8], buffer: usize) -> Result<Vec<String>, String> {
        let patterns = automaton(b"qvornak\n^fenwyck\ngrombel$\n^$\n");
        let found = search(diff, &mut patterns.matcher(), buffer)?;
        assert!(!found.more);
        Ok(found.lines.iter().map(|line| String::from_utf8_lossy(line).strip_prefix(" (group \"g\") in ").unwrap().to_string()).collect())
    }

    const HEAD: &str = "diff --git a/f b/f\nindex 1..2 100644\n--- a/f\n+++ b/f\n";

    #[test]
    fn every_buffer_border() {
        // Two hunks, a file header that is content, a NUL, stray bytes, and no newline at the end.
        let diff = [
            HEAD.as_bytes(),
            b"@@ -3 +3,6 @@ void qvornak() {\n-old qvornak\n+++ b/x qvornak\n+fenwyck\n+a fenwyck\n+\n+x\xff\xe2qvo\0rnak\xc5\n+the grombel\n",
            b"@@ -20,0 +27 @@\n+last grombel\n\\ No newline at end of file\n",
            b"diff --git a/g b/g\n--- a/g\n+++ \"b/g\\tt\"\t\n@@ -0,0 +1 @@\n+qvornak",
        ]
        .concat();
        let expected = [
            "f:3: ++ b/x qvornak",
            "f:4: fenwyck",
            "f:6: ",
            "f:7: x\u{fffd}\u{fffd}qvornak\u{fffd}",
            "f:8: the grombel",
            "f:27: last grombel",
            "\"g\\tt\":1: qvornak",
        ];
        let headers = 48; // The longest header line; one that does not fit has to fail.
        for buffer in headers..diff.len() + 2 {
            let found = hits(&diff, buffer).unwrap();
            let found: Vec<&str> = found.iter().map(|line| line.trim_end_matches(" […]")).collect();
            assert_eq!(found, expected, "with a buffer of {buffer}");
        }
        for buffer in 4..30 {
            assert_eq!(hits(&diff, buffer), Err("a header line is too long".into()), "with a buffer of {buffer}");
        }
    }

    #[test]
    fn long_lines_across_every_border() {
        for before in 0..80 {
            for (text, hit) in [("qvornak", true), ("grombel", true), ("fenwyck", before == 0), ("grombel ", false), ("qvornal", false)] {
                let line = " ".repeat(before) + text;
                let diff = format!("{HEAD}@@ -1 +1,2 @@\n-{line}\n+{line}\n+end qvornak\n");
                for buffer in [20, 21, 32, 64] {
                    let found = hits(diff.as_bytes(), buffer).unwrap();
                    assert_eq!(found.len(), 1 + usize::from(hit), "{diff} with a buffer of {buffer}");
                    assert_eq!(found.last().unwrap(), "f:2: end qvornak");
                    if hit {
                        let cut = if line.len() + 1 >= buffer { " […]" } else { "" };
                        let shown = if cut.is_empty() { &line } else { &line[..buffer - 1] };
                        assert_eq!(found[0], format!("f:1: {shown}{cut}"));
                    }
                }
            }
        }
    }

    #[test]
    fn a_nul_at_every_border_of_a_long_line() {
        let patterns = automaton(b"a.b\n\\bqvornak\ngrombel$");
        let texts = [
            ("a\0b", true),
            ("a\0\0b", false),
            ("xqvo\0rnak", false),
            ("x\0qvo\0rnak", false),
            ("x\0qvornak", true),
            ("\0grombel\0", true),
            ("grombel\0x", false),
        ];
        for before in 0..40 {
            for (text, hit) in texts {
                let diff = format!("+{}{text}\n+end\n", "-".repeat(before));
                for buffer in [6, 7, 16] {
                    let found = search(diff.as_bytes(), &mut patterns.matcher(), buffer).unwrap();
                    assert_eq!(found.lines.len(), usize::from(hit), "{diff:?} with a buffer of {buffer}");
                }
            }
        }
    }

    #[test]
    fn a_damaged_diff_is_an_error() {
        let cases = [
            ("@@ -0,0 +1,2 @@\n+one\n", "ends inside"),
            ("@@ -1,2 +0,0 @@\n-one\n", "ends inside"),
            ("@@ -0,0 +1 @@\n-one\n", "longer than"),
            ("@@ -1 +0,0 @@\n+one\n", "longer than"),
            ("@@ -1 +1 @@\n?one\n", "neither"),
            ("@@ -x +y @@\n+one\n", "hunk header"),
            ("@@ -1 +1\n+one\n", "hunk header"),
            ("@@@ -1 -1 +1 @@@\n++one\n", "hunk header"),
            ("@@ -0,0 +99999999999999999999999 @@\n+one\n", "hunk header"),
        ];
        for (hunk, reason) in cases {
            let error = hits(format!("{HEAD}{hunk}").as_bytes(), 100).unwrap_err();
            assert!(error.contains(reason), "{hunk:?}: {error}");
        }
    }

    #[test]
    fn a_read_error_is_an_error() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("broken pipe"))
            }
        }
        for start in [HEAD.to_string(), format!("+{}", " ".repeat(500))] {
            let patterns = automaton(b"qvornak");
            assert_eq!(search(start.as_bytes().chain(Broken), &mut patterns.matcher(), 100), Err("broken pipe".into()));
        }
    }

    #[test]
    fn long_text_and_many_hits_are_cut() {
        let patterns = automaton(b"qvornak");
        for (length, cut) in [(993, false), (994, true), (3000, true)] {
            let diff = format!("+qvornak{}", "x".repeat(length));
            let found = search(diff.as_bytes(), &mut patterns.matcher(), 5000).unwrap();
            assert_eq!(found.lines[0].len(), " (group \"g\") in :1: ".len() + diff.len().min(1001) - 1 + if cut { " […]".len() } else { 0 });
        }
        let found = search("+qvornak\n".repeat(KEPT + 1).as_bytes(), &mut patterns.matcher(), 5000).unwrap();
        assert!(found.lines.len() == KEPT && found.more);
    }
}

//! The patterns file in TOML: groups of patterns, each with the folders in which it does not apply.
//!
//! ```toml
//! [groups.acme]
//! allowed_in = ["~/projects/acme"]
//! patterns = ['\bacme\b']
//! ```

use crate::matcher::usable;
use crate::pattern::{Pattern, Refusal};
use std::ffi::OsStr;
use std::ops::Range;
use std::path::{Path, PathBuf};
use toml::Spanned;
use toml::de::{DeTable, DeValue};

pub struct Group {
    pub name: String,
    pub patterns: Vec<Pattern>,
    pub allowed_in: Vec<String>,
}

/// What is wrong, and where. It never holds text of the file but the name of the group.
#[derive(Debug, PartialEq, Eq)]
pub struct Mistake {
    pub line: usize,
    pub group: Option<String>,
    pub reason: Refusal,
}

struct Reader<'a> {
    text: &'a str,
    group: Option<String>,
    mistakes: Vec<Mistake>,
}

impl Reader<'_> {
    fn mistake(&mut self, at: Range<usize>, reason: Refusal) {
        let line = 1 + self.text.bytes().take(at.start).filter(|b| *b == b'\n').count();
        self.mistakes.push(Mistake { line, group: self.group.clone(), reason });
    }

    /// The strings of an array, with their places.
    fn strings<'v>(&mut self, value: &'v Spanned<DeValue>, reason: Refusal) -> Vec<(Range<usize>, &'v str)> {
        let DeValue::Array(values) = value.get_ref() else {
            self.mistake(value.span(), reason);
            return vec![];
        };
        let mut strings = vec![];
        for value in values {
            match value.get_ref() {
                DeValue::String(text) => strings.push((value.span(), &**text)),
                _ => self.mistake(value.span(), reason),
            }
        }
        strings
    }

    fn group(&mut self, name: &str, value: &Spanned<DeValue>) -> Option<Group> {
        self.group = Some(name.to_string());
        if name.is_empty() {
            self.mistake(value.span(), "the name of the group is empty");
        }
        let DeValue::Table(table) = value.get_ref() else {
            self.mistake(value.span(), "a group has to be a table such as [groups.name]");
            return None;
        };
        for (key, _) in table.iter() {
            if !matches!(&**key.get_ref(), "patterns" | "allowed_in") {
                self.mistake(key.span(), "a group can only have the keys patterns and allowed_in");
            }
        }
        let mut group = Group { name: name.to_string(), patterns: vec![], allowed_in: vec![] };
        if let Some(value) = table.get("allowed_in") {
            for (at, folder) in self.strings(value, "allowed_in has to be an array of strings") {
                if folder.contains(is_hidden) {
                    self.mistake(at, "a folder in allowed_in has a control character or an invisible character. Type it again instead of pasting it");
                } else if !(folder.starts_with('/') || folder.starts_with("~/")) {
                    self.mistake(at, "a folder in allowed_in has to start with / or ~/");
                }
                group.allowed_in.push(folder.to_string());
            }
        }
        match table.get("patterns") {
            None => self.mistake(value.span(), "the group has no patterns"),
            Some(value) => {
                let before = self.mistakes.len();
                let texts = self.strings(value, "patterns has to be an array of strings");
                if texts.is_empty() && self.mistakes.len() == before {
                    self.mistake(value.span(), "the group has no patterns");
                }
                for (at, text) in texts {
                    // In double quotes, \b is a backspace. The pattern would then match nothing, and nobody would notice.
                    let pattern = if text.contains(is_control) {
                        Err(CONTROL)
                    } else if text.contains(is_hidden) {
                        Err(INVISIBLE)
                    } else {
                        usable(text)
                    };
                    match pattern {
                        Ok(pattern) => group.patterns.push(pattern),
                        Err(reason) => self.mistake(at, reason),
                    }
                }
            }
        }
        Some(group)
    }
}

const CONTROL: Refusal = "a pattern has a newline or another control character. Write it in single quotes, where \\b stays \\b";
const INVISIBLE: Refusal = "a pattern has an invisible character, such as a no-break space or a zero-width space. Type it again instead of pasting it";

fn is_control(c: char) -> bool {
    c.is_control() && c != '\t'
}

/// A text copied from a chat or a web page can hold such a character. It would then match nothing, and nobody would see why.
fn is_hidden(c: char) -> bool {
    is_control(c) || matches!(c, '\u{A0}' | '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202F}' | '\u{2060}' | '\u{FEFF}')
}

/// Reads the file and checks every group, also those that do not apply here, so that a mistake shows at once.
pub fn read(file: &[u8]) -> Result<Vec<Group>, Vec<Mistake>> {
    let Ok(text) = std::str::from_utf8(file) else {
        return Err(vec![Mistake { line: 1, group: None, reason: "the file is not UTF-8" }]);
    };
    let mut reader = Reader { text, group: None, mistakes: vec![] };
    let document = match DeTable::parse(text) {
        Ok(document) => document,
        Err(error) => {
            // The message of the parser is not shown, because it could quote the file.
            let reason = if error.message() == "duplicate key" { "a key or a group stands in the file twice" } else { "this is not valid TOML" };
            reader.mistake(error.span().unwrap_or_default(), reason);
            return Err(reader.mistakes);
        }
    };
    let mut groups = vec![];
    for (key, value) in document.get_ref().iter() {
        match value.get_ref() {
            _ if &**key.get_ref() != "groups" => reader.mistake(key.span(), "the file can only have the table groups"),
            DeValue::Table(table) => {
                for (name, value) in table.iter() {
                    groups.extend(reader.group(name.get_ref(), value).map(|group| (name.span().start, group)));
                }
                reader.group = None;
            }
            _ => reader.mistake(value.span(), "groups has to be a table"),
        }
    }
    if groups.is_empty() && reader.mistakes.is_empty() {
        reader.mistake(0..0, "the file has no groups");
    }
    if !reader.mistakes.is_empty() {
        reader.mistakes.sort_by_key(|mistake| mistake.line);
        return Err(reader.mistakes);
    }
    // The parser sorts by name.
    groups.sort_by_key(|(at, _)| *at);
    Ok(groups.into_iter().map(|(_, group)| group).collect())
}

/// Whether the group does not apply to the repository with this git directory, which has to be a resolved path.
///
/// A folder that cannot be resolved, for example because it does not exist here, holds nothing.
pub fn is_off(allowed_in: &[String], git_directory: &Path, home: Option<&OsStr>) -> bool {
    allowed_in.iter().any(|folder| {
        let folder = match (folder.strip_prefix("~/"), home) {
            (None, _) => PathBuf::from(folder),
            (Some(rest), Some(home)) if Path::new(home).is_absolute() => Path::new(home).join(rest.trim_start_matches('/')),
            _ => return false,
        };
        // starts_with compares whole parts of the path.
        folder.canonicalize().is_ok_and(|folder| git_directory.starts_with(folder))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_in_the_order_of_the_file() {
        let file = r#"
            [groups.zeta]
            patterns = ['\bacme\b', "o'brien", "tab\tbed"] # a comment
            [groups."with space"]
            allowed_in = ["~/a", '/b/']
            patterns = [
              'corp', # another one
            ]
            [groups.alpha]
            allowed_in = []
            patterns = ['x{2}']
        "#;
        let groups = read(file.as_bytes()).ok().unwrap();
        assert_eq!(groups.iter().map(|group| &group.name[..]).collect::<Vec<_>>(), ["zeta", "with space", "alpha"]);
        assert_eq!(groups[1].allowed_in, ["~/a", "/b/"]);
        assert_eq!(groups.iter().map(|group| group.patterns.len()).collect::<Vec<_>>(), [3, 1, 1]);
        assert!(read(b"groups.a = { patterns = ['x'] }").is_ok());
        assert!(read(b"[groups.a]\r\npatterns = ['x']\r\n").is_ok());
    }

    /// The marks of an editor that saves for Windows must not become a part of a pattern, which would then match nothing.
    #[test]
    fn a_byte_order_mark_and_windows_line_ends_change_no_pattern() {
        let mut groups = read(b"\xEF\xBB\xBF[groups.a]\r\npatterns = [\r\n  '^acme$',\r\n  'corp',\r\n]\r\n").ok().unwrap();
        let patterns = crate::matcher::Patterns::join(&[(String::new(), std::mem::take(&mut groups[0].patterns))]).unwrap();
        let found = [&b"acme"[..], b"a corp", b"acm", b"acme\r"].map(|line| patterns.matcher().is_match(line).unwrap());
        assert_eq!(found, [true, true, false, false]);
    }

    #[test]
    fn an_invisible_character_in_a_pattern_or_a_folder_is_a_mistake() {
        let invisible = "\u{A0}\u{AD}\u{200B}\u{200C}\u{200D}\u{200E}\u{200F}\u{2028}\u{2029}\u{202A}\u{202B}\u{202C}\u{202D}\u{202E}\u{202F}\u{2060}\u{FEFF}";
        let refused = |file: &str, reason: &str| {
            let mistakes = read(file.as_bytes()).err().unwrap_or_else(|| panic!("{file:?} is accepted"));
            assert_eq!(mistakes.len(), 1, "{file:?}: {mistakes:?}");
            assert_eq!((mistakes[0].line, mistakes[0].group.as_deref()), (3, Some("a")), "{file:?}");
            assert!(mistakes[0].reason.contains(reason) && !mistakes[0].reason.contains("secret"), "{file:?}: {mistakes:?}");
        };
        for c in invisible.chars() {
            for text in [format!("{c}secret"), format!("sec{c}ret"), format!("secret{c}")] {
                refused(&format!("[groups.a]\nallowed_in = ['/x']\npatterns = ['{text}']"), "a pattern has an invisible character");
            }
            for folder in [format!("{c}/secret"), format!("~/sec{c}ret"), format!("/secret{c}")] {
                refused(&format!("[groups.a]\npatterns = ['x']\nallowed_in = ['{folder}']"), "a folder in allowed_in has a control character or an invisible");
            }
            let escaped = format!("\\u{:04X}", u32::from(c));
            refused(&format!("[groups.a]\n\npatterns = [\"secret{escaped}\"]"), "a pattern has an invisible character");
        }
        for escaped in ["\\u0000", "\\n", "\\b"] {
            refused(&format!("[groups.a]\npatterns = ['x']\nallowed_in = [\"/secret{escaped}\"]"), "a folder in allowed_in has a control character");
        }
        // The neighbors of the refused characters, and other text outside ASCII.
        for c in "\u{A1}\u{AC}\u{AE}\u{2010}\u{2027}\u{2030}ř中".chars() {
            assert!(read(format!("[groups.a]\npatterns = ['x{c}y']\nallowed_in = ['/x{c}y']").as_bytes()).is_ok(), "{c:?}");
        }
    }

    #[test]
    fn mistakes() {
        type Expected<'a> = (usize, Option<&'a str>, &'a str);
        let cases: &[(&str, &[Expected])] = &[
            ("", &[(1, None, "no groups")]),
            ("# only a comment\n", &[(1, None, "no groups")]),
            ("[groups]\n", &[(1, None, "no groups")]),
            ("[[groups]]\npatterns = ['x']", &[(1, None, "groups has to be a table")]),
            ("groups = 'x'", &[(1, None, "groups has to be a table")]),
            ("title = 'x'\n[groups.a]\npatterns = ['x']", &[(1, None, "only have the table groups")]),
            ("[group.a]\npatterns = ['x']", &[(1, None, "only have the table groups")]),
            ("[groups.a]\n", &[(1, Some("a"), "has no patterns")]),
            ("[groups.a]\npatterns = []", &[(2, Some("a"), "has no patterns")]),
            ("[groups]\na = 1", &[(2, Some("a"), "has to be a table")]),
            ("[[groups.a]]\npatterns = ['x']", &[(1, Some("a"), "has to be a table")]),
            ("[groups.\"\"]\npatterns = ['x']", &[(1, Some(""), "name of the group is empty")]),
            ("[groups.a]\npatterns = 'x'", &[(2, Some("a"), "array of strings")]),
            ("[groups.a]\npatterns = [\n'x',\n1,\n['y']]", &[(4, Some("a"), "array of strings"), (5, Some("a"), "array of strings")]),
            ("[groups.a]\npatterns = ['x']\nallowed = ['/x']", &[(3, Some("a"), "only have the keys")]),
            ("[groups.a]\npatterns = ['x']\n[groups.a.b]\npatterns = ['y']", &[(3, Some("a"), "only have the keys")]),
            ("[groups.a]\npatterns = ['x']\nallowed_in = '/x'", &[(3, Some("a"), "array of strings")]),
            ("[groups.a]\nallowed_in = ['x', '', '~', '~me/x', './x', '/ok']\npatterns = ['x']", &[(2, Some("a"), "start with / or ~/"); 5]),
            ("[groups.a]\npatterns = ['x', '']", &[(2, Some("a"), "it is empty")]),
            ("[groups.a]\npatterns = [\"\\bacme\\b\"]", &[(2, Some("a"), "single quotes")]),
            (
                "[groups.a]\npatterns = ['''x\ny''', \"x\\u0000\", \"x\\r\"]",
                &[(2, Some("a"), "single quotes"), (3, Some("a"), "single quotes"), (3, Some("a"), "single quotes")],
            ),
            (
                "[groups.a]\npatterns = ['x',\n'(a)+', '\\d']\n[groups.b]\npatterns = ['z*']",
                &[(3, Some("a"), "repetition after parentheses"), (3, Some("a"), "needs none"), (5, Some("b"), "matches every line")],
            ),
            ("[groups.a]\npatterns = ['x']\npatterns = ['y']", &[(3, None, "twice")]),
            ("[groups.a]\npatterns = ['x']\n[groups.a]\nallowed_in = []", &[(3, None, "twice")]),
            ("[groups.a]\npatterns = [\n'secret\n]", &[(3, None, "not valid TOML")]),
            ("[groups.a]\npatterns = [\"\\.secret\"]", &[(2, None, "not valid TOML")]),
            ("[groups.a\n", &[(1, None, "not valid TOML")]),
            ("acme\n\\bcorp\\b\n", &[(1, None, "not valid TOML")]),
        ];
        for (file, expected) in cases {
            let mistakes = read(file.as_bytes()).err().unwrap_or_else(|| panic!("{file:?} is accepted"));
            assert_eq!(mistakes.len(), expected.len(), "{file:?}: {mistakes:?}");
            for (mistake, (line, group, reason)) in mistakes.iter().zip(*expected) {
                assert_eq!((mistake.line, mistake.group.as_deref()), (*line, *group), "{file:?}: {mistakes:?}");
                assert!(mistake.reason.contains(reason) && !mistake.reason.contains("secret"), "{file:?}: {mistakes:?}");
            }
        }
        assert_eq!(read(b"\xff").err().unwrap()[0].reason, "the file is not UTF-8");
    }
}

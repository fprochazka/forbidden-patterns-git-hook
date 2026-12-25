//! `commit-msg`: checks the message. It never writes the message file.

use crate::Check;
use crate::git::Git;
use crate::matcher::Matcher;
use crate::setting::Setting;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The end of the line below which `git commit -v` puts the diff. The comment string stands before it.
const CUT: &[u8] = b" ------------------------ >8 ------------------------";

const REFUSED: &str = "commit-msg: checking the message failed, refusing the commit.\n";

struct Hit<'a> {
    line_number: usize,
    text: &'a [u8],
    below_cut: bool,
}

pub fn check(file: &[u8]) -> Check {
    let file = Path::new(OsStr::from_bytes(file));
    if !file.is_file() {
        return Err(b"commit-msg: no commit message file passed.\n".to_vec());
    }
    let setting = Setting::ask("commit-msg", "the message", REFUSED)?;
    // git sets GIT_EDITOR to : for the hook when it opened no editor. It then keeps every line of the message.
    let edited = std::env::var_os("GIT_EDITOR").is_none_or(|editor| editor != ":");
    let comment = if edited { removed_comments().map_err(refused)? } else { None };
    let patterns = setting.patterns()?;
    let message = std::fs::read(file).map_err(|e| refused(format!("the message cannot be read: {e}")))?;

    let mut hits = search(&message, comment.as_deref(), &mut patterns.matcher()).map_err(refused)?;
    if edited {
        drop_lines_of_the_diff(&mut hits).map_err(refused)?;
    }
    if hits.is_empty() {
        return Ok(());
    }
    let mut out = vec![];
    for hit in &hits {
        out.extend([format!("commit-msg: forbidden identifier on line {}: ", hit.line_number).as_bytes(), hit.text, b"\n"].concat());
    }
    out.extend(format!("commit-msg: {} message line(s) match a forbidden pattern. Reword the message.\n", hits.len()).bytes());
    if hits.iter().any(|hit| hit.below_cut) {
        out.extend(b"commit-msg: some of them stand below the cut line. If git put them there for `git commit -v`, commit without -v.\n");
    }
    Err(out)
}

fn refused(reason: String) -> Vec<u8> {
    format!("commit-msg: {reason}.\n{REFUSED}").into()
}

/// The start of the lines that git removes from an edited message, None when git keeps them or when that is not known.
///
/// A cleanup mode from the command line is not visible here. With one that keeps comments, git commits them unchecked.
fn removed_comments() -> Result<Option<Vec<u8>>, String> {
    let (settings, code) = Git::start(&["config", "-z", "--get-regexp", r"^(core\.comment(string|char)|commit\.cleanup)$"])?.read()?;
    // git config returns 1 when no key matches.
    if code != Some(0) && (code != Some(1) || !settings.is_empty()) {
        return Err("git config failed, so the comment lines of the message are not known".into());
    }
    let (mut comment, mut removes) = (&b"#"[..], true);
    for setting in settings.split(|b| *b == 0).filter(|setting| !setting.is_empty()) {
        // A key and its value have a newline between them; a key without a value has none. The last one of both comment keys wins.
        let (key, value) = setting.split_at(setting.iter().position(|b| *b == b'\n').unwrap_or(setting.len()));
        let value = value.get(1..).unwrap_or_default();
        if key == b"commit.cleanup" {
            removes = matches!(value, b"default" | b"strip");
        } else {
            comment = value;
        }
    }
    let known = !comment.is_empty() && !comment.eq_ignore_ascii_case(b"auto");
    Ok((removes && known).then(|| comment.to_vec()))
}

fn search<'a>(message: &'a [u8], comment: Option<&[u8]>, matcher: &mut Matcher) -> Result<Vec<Hit<'a>>, String> {
    let mut hits = vec![];
    let mut below_cut = false;
    // The text after the last newline is a line too. When the message ends in a newline it is empty and git has no such line.
    let message = message.strip_suffix(b"\n").unwrap_or(message);
    for (i, text) in message.split(|b| *b == b'\n').enumerate() {
        if !comment.is_some_and(|comment| text.starts_with(comment)) && matcher.is_match(text)? {
            hits.push(Hit { line_number: i + 1, text, below_cut });
        }
        below_cut |= text.ends_with(CUT);
    }
    Ok(hits)
}

/// Lets hits below the cut line pass when the diff of this commit has the same line.
///
/// `git commit -v` puts that diff there and removes it after this hook. The hook cannot see whether -v was given, and without
/// it git would commit the text. That does no harm for these lines: each is content or a path of HEAD, of its parent, or of
/// the tree that this commit stores, so the message tells nothing new. Any other line stays a hit.
fn drop_lines_of_the_diff(hits: &mut Vec<Hit>) -> Result<(), String> {
    // With --amend the diff is the one against the parent of HEAD.
    for base in [None, Some("HEAD^")] {
        if !hits.iter().any(|hit| hit.below_cut) {
            break;
        }
        let command: Vec<&str> = ["diff", "--cached", "--no-ext-diff", "--no-color"].into_iter().chain(base).chain(["--"]).collect();
        let (diff, code) = Git::start_silent(&command)?.read()?;
        if code == Some(0) {
            let lines: HashSet<&[u8]> = diff.split(|b| *b == b'\n').collect();
            hits.retain(|hit| !(hit.below_cut && lines.contains(hit.text)));
        }
    }
    Ok(())
}

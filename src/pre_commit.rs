//! `pre-commit`: checks the lines and the paths that the staged change adds.

use crate::Check;
use crate::diff::{self, Hits};
use crate::git::Git;
use crate::matcher::Patterns;
use crate::paths;
use crate::setting::Setting;
use std::collections::HashSet;
use std::thread;

const REFUSED: &str = "pre-commit: checking the staged changes failed, refusing the commit.\n";
/// Fixed prefixes and no color, whatever the config of the user says.
const DIFF: [&str; 7] = ["diff", "--cached", "--unified=0", "--no-color", "--no-relative", "--src-prefix=a/", "--dst-prefix=b/"];
/// Without renames, so that a new name for an old file counts as added.
const ADDED_PATHS: [&str; 7] = ["diff", "--cached", "--name-only", "-z", "--no-renames", "--diff-filter=A", "--no-relative"];

pub fn check() -> Check {
    // All git calls run at once: git needs most of the time, and one after the other they need twice as long.
    let setting = Setting::ask("pre-commit", "the commit", REFUSED)?;
    // A diff or textconv driver can hide a name that is in the file, or show one in a file that git calls binary. So the diff is
    // searched as the file is and as the drivers show it.
    let raw = Git::start(&[&DIFF[..], &["--no-ext-diff", "--no-textconv"]].concat()).map_err(refused)?;
    let driven = Git::start(&DIFF).map_err(refused)?;
    let added = Git::start(&ADDED_PATHS).map_err(refused)?;
    #[cfg(feature = "panic-for-tests")]
    #[allow(clippy::panic)]
    if !DIFF.is_empty() {
        panic!("a panic for the tests");
    }
    let Some(patterns) = setting.patterns()? else { return Ok(()) };

    let (raw, driven, paths) = thread::scope(|scope| {
        let driven = thread::Builder::new().spawn_scoped(scope, || search_diff(driven, &patterns));
        let paths = thread::Builder::new().spawn_scoped(scope, || search_paths(added, &patterns));
        let raw = search_diff(raw, &patterns);
        let lost = |_| "a thread cannot be started".to_string();
        let driven = driven.map_err(lost).and_then(|t| t.join().unwrap_or_else(|_| Err("a thread stopped".into())));
        let paths = paths.map_err(lost).and_then(|t| t.join().unwrap_or_else(|_| Err("a thread stopped".into())));
        (raw, driven, paths)
    });
    report(raw.map_err(refused)?, driven.map_err(refused)?, paths.map_err(refused)?)
}

fn refused(reason: String) -> Vec<u8> {
    format!("pre-commit: {reason}.\n{REFUSED}").into()
}

fn search_diff(mut git: Git, patterns: &Patterns) -> Result<Hits, String> {
    // The pipe is closed when the search ends, also when it ends early, so that git cannot wait for it.
    let hits = diff::search(git.output()?, &mut patterns.matcher(), diff::BUFFER);
    let code = git.finish()?;
    let cause = "reading the staged diff failed, see the errors above. A diff or textconv driver from the git config can be the cause";
    match hits {
        Ok(hits) if code == Some(0) => Ok(hits),
        Ok(_) => Err(cause.into()),
        Err(reason) => Err(format!("the staged diff cannot be searched: {reason}.\npre-commit: {cause}")),
    }
}

fn search_paths(git: Git, patterns: &Patterns) -> Result<Vec<(String, Vec<u8>)>, String> {
    match git.read()? {
        (added, Some(0)) => paths::search(&added, &mut patterns.matcher()),
        _ => Err("reading the list of new paths failed, see the errors above".into()),
    }
}

fn report(raw: Hits, driven: Hits, paths: Vec<(String, Vec<u8>)>) -> Check {
    let more = raw.more || driven.more;
    let mut seen = HashSet::new();
    let mut out = vec![];
    for line in raw.lines.iter().chain(&driven.lines) {
        if seen.insert(line) {
            out.extend([b"pre-commit: forbidden identifier", &line[..], b"\n"].concat());
        }
    }
    if !seen.is_empty() {
        let more = if more { "more than " } else { "" };
        out.extend(
            format!(
                "pre-commit: {more}{} staged line(s) match a forbidden pattern. Remove them, or amend the pattern file if the match is wrong.\n",
                seen.len()
            )
            .bytes(),
        );
    }
    for (group, path) in &paths {
        out.extend(format!("pre-commit: forbidden identifier (group {group:?}) in the path {}\n", paths::quoted(path)).bytes());
    }
    if !paths.is_empty() {
        out.extend(
            format!(
                "pre-commit: {} new path(s) match a forbidden pattern. Rename them.\n\
                 pre-commit: only a person may decide that the name of a directory can be published, never a coding agent. That person runs once: \
                 FORBIDDEN_PATTERNS_ALLOW_DIR=<directory> git commit\n",
                paths.len()
            )
            .bytes(),
        );
    }
    if out.is_empty() { Ok(()) } else { Err(out) }
}

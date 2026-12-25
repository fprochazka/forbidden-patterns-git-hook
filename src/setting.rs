//! Finds and reads the patterns file that `hooks.forbiddenPatternsFile` names.

use crate::git::Git;
use crate::matcher::{Patterns, Unusable};
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// The git call for the path, started early so that it runs beside the others.
pub struct Setting {
    git: Git,
    hook: &'static str,
    checks: &'static str,
    refused: &'static str,
}

impl Setting {
    /// `hook` starts every message, `checks` says what cannot be checked without patterns, `refused` is the last line after a failure.
    pub fn ask(hook: &'static str, checks: &'static str, refused: &'static str) -> Result<Setting, Vec<u8>> {
        let git = Git::start(&["config", "-z", "--path", "--get", "hooks.forbiddenPatternsFile"]).map_err(|e| format!("{hook}: {e}.\n{refused}"))?;
        Ok(Setting { git, hook, checks, refused })
    }

    pub fn patterns(self) -> Result<Patterns, Vec<u8>> {
        let Setting { git, hook, checks, refused } = self;
        let (path, code) = git.read().map_err(|e| format!("{hook}: {e}.\n{refused}"))?;
        // git config returns 1 for a key that is not set.
        if !matches!(code, Some(0 | 1)) {
            return Err(format!("{hook}: git config failed, so the forbidden-patterns file is not known.\n{refused}").into());
        }
        let path = path.strip_suffix(b"\0").unwrap_or(&path);
        let file = Path::new(OsStr::from_bytes(path));
        if code != Some(0) || !file.is_file() {
            return Err(format!(
                "{hook}: no forbidden-patterns file, refusing to check {checks}.\n\
                 {hook}: write one extended regex per line to a file outside this repo, then run: git config hooks.forbiddenPatternsFile <path to that file>\n"
            )
            .into());
        }
        // A file that cannot be read is treated as one without patterns; both block.
        Patterns::read(&std::fs::read(file).unwrap_or_default()).map_err(|unusable| match unusable {
            Unusable::Empty => {
                let start = format!(
                    "{hook}: the forbidden-patterns file holds no patterns, refusing to check {checks}.\n{hook}: write one extended regex per line to "
                );
                [start.as_bytes(), path, b", or unset hooks.forbiddenPatternsFile to disable the guard.\n"].concat()
            }
            Unusable::Refused(lines) => {
                let lines =
                    lines.iter().map(|(n, reason)| format!("{hook}: the pattern on line {n} of the forbidden-patterns file cannot be used: {reason}.\n"));
                (lines.collect::<String>() + refused).into()
            }
            Unusable::TooLarge => {
                format!("{hook}: all patterns of the forbidden-patterns file together need more memory than the program allows.\n{refused}").into()
            }
        })
    }
}

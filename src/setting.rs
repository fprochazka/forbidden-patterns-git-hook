//! Reads the patterns file that `hooks.forbiddenPatternsFile` names, and joins the groups that apply to this repository.

use crate::git::Git;
use crate::groups::{self, Mistake};
use crate::matcher::Patterns;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The git calls for the setting, started early so that they run beside the others.
pub struct Setting {
    git: Git,
    /// Where the repository lies. The answer is read only when the file has a group with folders.
    place: Git,
    hook: &'static str,
    checks: &'static str,
    refused: &'static str,
}

/// What to write into a patterns file.
const FORM: &str = "[groups.everywhere]\npatterns = ['first pattern', 'second pattern']\n";

impl Setting {
    /// `hook` starts every message, `checks` says what cannot be checked without patterns, `refused` is the last line after a failure.
    pub fn ask(hook: &'static str, checks: &'static str, refused: &'static str) -> Result<Setting, Vec<u8>> {
        let start = |args: &[&str]| Git::start(args).map_err(|e| format!("{hook}: {e}.\n{refused}"));
        let git = start(&["config", "-z", "--path", "--get", "hooks.forbiddenPatternsFile"])?;
        Ok(Setting { git, place: start(&["rev-parse", "--git-common-dir"])?, hook, checks, refused })
    }

    /// The patterns that apply to this repository. None when the file allows all of them here.
    pub fn patterns(self) -> Result<Option<Patterns>, Vec<u8>> {
        let Setting { git, place, hook, checks, refused } = self;
        let failed = |reason: &str| format!("{hook}: {reason}.\n{refused}").into_bytes();
        let (path, code) = git.read().map_err(|e| failed(&e))?;
        // git config returns 1 for a key that is not set.
        if !matches!(code, Some(0 | 1)) {
            return Err(failed("git config failed, so the forbidden-patterns file is not known"));
        }
        let path = path.strip_suffix(b"\0").unwrap_or(&path);
        let file = Path::new(OsStr::from_bytes(path));
        if code != Some(0) || !file.is_file() {
            return Err(format!(
                "{hook}: no forbidden-patterns file, refusing to check {checks}.\n\
                 {hook}: write the patterns to a file outside this repo, then run: git config hooks.forbiddenPatternsFile <path to that file>\n\
                 {hook}: the file looks like this:\n{FORM}"
            )
            .into());
        }
        let text = std::fs::read(file).map_err(|e| failed(&format!("the forbidden-patterns file cannot be read: {e}")))?;
        let mut groups = groups::read(&text).map_err(|mistakes| mistake_lines(hook, &mistakes) + refused)?;
        if groups.iter().any(|group| !group.allowed_in.is_empty())
            && let Some(place) = git_directory(place).map_err(|e| failed(&e))?
        {
            let home = std::env::var_os("HOME");
            groups.retain(|group| !groups::is_off(&group.allowed_in, &place, home.as_deref()));
        }
        if groups.is_empty() {
            return Ok(None);
        }
        let groups: Vec<_> = groups.into_iter().map(|group| (group.name, group.patterns)).collect();
        let patterns =
            Patterns::join(&groups).ok_or_else(|| failed("all patterns of the forbidden-patterns file together need more memory than the program allows"))?;
        Ok(Some(patterns))
    }
}

fn mistake_lines(hook: &str, mistakes: &[Mistake]) -> String {
    let group = |mistake: &Mistake| mistake.group.as_ref().map(|name| format!(", in the group {name:?}")).unwrap_or_default();
    let lines: String =
        mistakes.iter().map(|m| format!("{hook}: the forbidden-patterns file cannot be used. Line {}{}: {}.\n", m.line, group(m), m.reason)).collect();
    // A mistake outside every group says that the file as a whole has another form.
    if mistakes.iter().any(|mistake| mistake.group.is_none()) { lines + &format!("{hook}: the file looks like this:\n{FORM}") } else { lines }
}

/// The git directory that all worktrees of this repository share, with every symlink resolved. A worktree in another place
/// therefore follows its repository, and a submodule its parent. None when the path cannot be resolved.
fn git_directory(answer: Git) -> Result<Option<PathBuf>, String> {
    let (path, code) = answer.read()?;
    let path = path.strip_suffix(b"\n").unwrap_or(&path);
    if code != Some(0) || path.is_empty() {
        return Err("git rev-parse failed, so the directory of the repository is not known".into());
    }
    Ok(Path::new(OsStr::from_bytes(path)).canonicalize().ok())
}

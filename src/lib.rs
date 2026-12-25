//! The two checks of the git hook, `pre-commit` and `commit-msg`, and the pattern matcher they share.
#![forbid(unsafe_code)]

mod commit_msg;
mod diff;
mod git;
mod groups;
pub mod matcher;
mod paths;
pub mod pattern;
mod pre_commit;
mod setting;

/// Ok lets the commit pass. An error blocks it and holds the lines to print, always at least one.
pub type Check = Result<(), Vec<u8>>;

pub fn run(args: &[&[u8]]) -> Check {
    match args {
        [b"pre-commit"] => pre_commit::check(),
        [b"commit-msg", file] => commit_msg::check(file),
        _ => Err(b"usage: forbidden-patterns-git-hook pre-commit | commit-msg <message file> | --version\n".to_vec()),
    }
}

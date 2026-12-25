//! The check of the git hook `pre-commit` and its pattern matcher.
#![forbid(unsafe_code)]

mod diff;
mod git;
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
        _ => Err(b"usage: forbidden-patterns-git-hook pre-commit | --version\n".to_vec()),
    }
}

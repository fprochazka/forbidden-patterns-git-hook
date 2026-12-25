//! Starts git and never takes a failed git for a result.

use std::io::Read;
use std::process::{Child, ChildStdout, Command, Stdio};

pub struct Git {
    child: Child,
}

impl Git {
    /// Starts git with its output in a pipe. Its errors go to the terminal.
    pub fn start(args: &[&str]) -> Result<Git, String> {
        Git::start_with(args, Stdio::inherit())
    }

    /// For a call that is allowed to fail, such as one that asks for HEAD before the first commit.
    pub fn start_silent(args: &[&str]) -> Result<Git, String> {
        Git::start_with(args, Stdio::null())
    }

    fn start_with(args: &[&str], errors: Stdio) -> Result<Git, String> {
        let child = Command::new("git").args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(errors).spawn();
        child.map(|child| Git { child }).map_err(|e| format!("git cannot be started: {e}"))
    }

    /// The output, once. The caller has to drop it before `finish`, or git waits forever for somebody who reads.
    pub fn output(&mut self) -> Result<ChildStdout, String> {
        self.child.stdout.take().ok_or_else(|| "the output of git is gone".to_string())
    }

    /// Waits for git and returns its exit code, None after a signal.
    pub fn finish(mut self) -> Result<Option<i32>, String> {
        drop(self.child.stdout.take());
        self.child.wait().map(|status| status.code()).map_err(|e| format!("git cannot be waited for: {e}"))
    }

    /// The whole output and the exit code.
    pub fn read(mut self) -> Result<(Vec<u8>, Option<i32>), String> {
        let mut text = vec![];
        self.output()?.read_to_end(&mut text).map_err(|e| format!("the output of git cannot be read: {e}"))?;
        Ok((text, self.finish()?))
    }
}

impl Drop for Git {
    /// Stops a git whose result nobody needs any more. After `finish` this does nothing.
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

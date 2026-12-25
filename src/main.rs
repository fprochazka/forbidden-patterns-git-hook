use std::io::Write;
use std::os::unix::ffi::OsStrExt;

fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let args: Vec<&[u8]> = args.iter().map(|a| a.as_bytes()).collect();
    if args == [b"--version"] {
        let _ = writeln!(std::io::stdout(), "forbidden-patterns-git-hook {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let Err(message) = forbidden_patterns_git_hook::run(&args) {
        // The commit is refused whether or not anybody can read why.
        let _ = std::io::stderr().write_all(&message);
        std::process::exit(1);
    }
}

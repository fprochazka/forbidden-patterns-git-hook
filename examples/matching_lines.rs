//! matching_lines <patterns file> <text file>: for the comparison with grep in tests/. Reads one pattern per line and prints for
//! each `<line> M <numbers of the matching text lines>` or `<line> R <why it is refused>`.
use forbidden_patterns_git_hook::matcher::{Patterns, usable};
use std::error::Error;
use std::io::{BufWriter, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(patterns), Some(text)) = (args.next(), args.next()) else { return Err("usage: matching_lines <patterns file> <text file>".into()) };
    let (patterns, text) = (std::fs::read(patterns)?, std::fs::read(text)?);
    let text = text.strip_suffix(b"\n").unwrap_or(&text);
    let mut out = BufWriter::new(std::io::stdout().lock());
    for (i, line) in patterns.strip_suffix(b"\n").unwrap_or(&patterns).split(|b| *b == b'\n').enumerate() {
        match std::str::from_utf8(line).map_err(|_| "it is not UTF-8").and_then(usable) {
            Err(reason) => writeln!(out, "{} R {reason}", i + 1)?,
            Ok(pattern) => {
                let one = Patterns::join(&[(String::new(), vec![pattern])]).ok_or("the pattern is too large")?;
                let mut matcher = one.matcher();
                write!(out, "{} M ", i + 1)?;
                for (n, line) in text.split(|b| *b == b'\n').enumerate() {
                    if matcher.is_match(line).map_err(|_| "the search gave up")? {
                        write!(out, "{},", n + 1)?;
                    }
                }
                writeln!(out)?;
            }
        }
    }
    Ok(out.flush()?)
}

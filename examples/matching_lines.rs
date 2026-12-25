//! matching_lines <patterns file> <text file>: for the comparison with grep in tests/. Prints one line per pattern:
//! `<line> M <numbers of the matching text lines>` or `<line> R <why it is refused>`.
use forbidden_patterns_git_hook::matcher::{Patterns, Unusable};
use std::error::Error;
use std::io::{BufWriter, Write};

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let (Some(patterns), Some(text)) = (args.next(), args.next()) else { return Err("usage: matching_lines <patterns file> <text file>".into()) };
    let (patterns, text) = (std::fs::read(patterns)?, std::fs::read(text)?);
    let text = text.strip_suffix(b"\n").unwrap_or(&text);
    let mut out = BufWriter::new(std::io::stdout().lock());
    for (i, line) in patterns.split(|b| *b == b'\n').enumerate() {
        match Patterns::read(line) {
            Err(Unusable::Empty) => {}
            Err(Unusable::Refused(reasons)) => writeln!(out, "{} R {}", i + 1, reasons.iter().map(|(_, reason)| *reason).collect::<String>())?,
            Err(Unusable::TooLarge) => writeln!(out, "{} R too large", i + 1)?,
            Ok(one) => {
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

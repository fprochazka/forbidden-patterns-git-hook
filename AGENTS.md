# forbidden-patterns-git-hook

A git hook in Rust that refuses commits which add a forbidden word. [README.md](README.md) says what it checks and which patterns it accepts.

## Hard rules

- **For an accepted pattern the program never finds less than `grep -aiE`**, in `en_US.UTF-8`, `cs_CZ.UTF-8` and `C`. That holds for lines with NUL bytes too. It may find more. Refuse syntax that you cannot translate with this guarantee.
- **Every failure blocks the commit and prints a line.** No `unwrap`, `expect` or `panic!` on input; clippy refuses them. A git call counts only when it exits with 0.
- **Never print a pattern**, also not in an error: the output can end up in a public log.
- **No private data here.** Invented words and `example.com` only, in code, tests and commit messages.
- **A setting in doubt makes the check stricter, never weaker.** An unknown key in the patterns file blocks. A folder that cannot be resolved switches no group off.
- The program never writes the message file, and it never suggests `--no-verify`.
- `FORBIDDEN_PATTERNS_ALLOW_DIR` is a decision of a person. Do not set it for a commit; ask.

## Structure

- `src/pattern.rs` reads one pattern and translates it for `regex-automata`. Its tests hold a second, slow matcher that works without the automaton.
- `src/groups.rs` reads the patterns file and decides whether a group applies here. Never print a message of the TOML parser: it could quote the file.
- `src/setting.rs` finds the patterns file and joins the groups that apply.
- `src/matcher.rs` searches a line for all patterns at once, also when the line arrives in pieces. It searches a line with a NUL byte twice, without the NUL and with it as a character.
- `src/diff.rs` walks `git diff`. It trusts the counts in the hunk headers, never the look of a line.
- `src/pre_commit.rs` runs all git calls at once: the setting, the place of the repository, the raw diff, the diff with drivers, and the new paths. `src/paths.rs` checks the paths.
- `src/commit_msg.rs` decides which lines of the message git keeps.
- `examples/matching_lines.rs` gives the matcher to the comparison with grep.

## Commands

```shell
cargo test                                                  # unit tests
cargo clippy --all-targets --all-features -- -D warnings
cargo fmt
tests/run.sh                                                # builds, then runs all Python tests against real git
tests/run.sh python3 tests/test_commits.py                  # one of them, against the last release build
```

`tests/run.sh` limits memory, processes and time with a systemd scope. The Python tests refuse to run without that limit, so start every one of them through it. Run one batch at a time. A test must never read an endless source such as `/dev/zero`, and a diff driver in a test must not call `git diff` without `--no-ext-diff`.

`tests/test_commits.py` takes the hook files from the README and `tests/test_config_hooks.py` takes the git config, so they also test that text.

## Proof against grep

Run this after every change of `src/pattern.rs` or `src/matcher.rs`, and after an upgrade of grep or glibc. It was green with GNU grep 3.11 and glibc 2.39, the versions of the CI runner. CI runs it on every push too: every character, 5,000 fixed random patterns, and 5,000 that change with every run. The last line of the output names the seeds, so `tests/run.sh python3 tests/fuzz.py <first seed> 5000` repeats a failure.

```shell
cargo build --release --example matching_lines
tests/run.sh python3 tests/exhaustive.py                    # every character and every pair of ASCII characters, about 90 s
tests/run.sh python3 tests/fuzz.py 0 10000                  # random patterns, about 120 s; use other seeds for more
```

You need the locales `en_US.UTF-8` and `cs_CZ.UTF-8`. Without them grep falls back to `C`, and the comparison proves less.

The fuzz found behavior that no manual describes. Keep these in mind before you accept more syntax:

- In `cs_CZ.UTF-8`, a negated bracket takes the two letters `ch` as one character.
- grep takes byte sequences of up to six bytes for one character.
- `[0-9]` can match digits of other scripts, and other ranges follow the collation of the locale.
- After a character outside ASCII, a repetition in the C locale repeats only the last byte.
- grep matches `a` with `(^a){2,}` and `_` with `^($)_($)`. That is why no repetition follows parentheses, and why an anchor in them is accepted only at that end of the pattern.

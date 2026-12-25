# forbidden-patterns-git-hook

A git hook that refuses a commit when it adds a word that must not be published: a customer, an internal host, the name of a project. It checks the added lines, the new paths and the commit message against a list of patterns.

The list stays outside the repository, because a list inside it would publish exactly the words it guards. One installed program serves all repositories.

## Install

You need Linux, git and a [Rust toolchain](https://rustup.rs).

```shell
git clone https://github.com/fprochazka/forbidden-patterns-git-hook.git
cd forbidden-patterns-git-hook
cargo install --locked --path .
```

This puts the program into `~/.cargo/bin`. To update it, run `git pull` and the last command again.

## Set it up in the git config

> **Warning:** this needs git 2.54 (released on 20 April 2026) or newer. An older git ignores these hooks without a message, so nothing is checked. Run `git --version` first. For an older git, use the hook files below. Other gits that work on the same clones may ignore the hooks without a message too: a git in a container, a git bundled with an IDE, or a program with its own git library.

1. Write [the patterns file](#the-patterns-file) outside every repository. Here it is `~/.config/forbidden-patterns.toml`.
2. Save this as `~/.config/forbidden-patterns.gitconfig`. The names in quotes are free, but a name must not be the name of a git event such as `pre-commit`.

   ```ini
   [hooks]
       forbiddenPatternsFile = ~/.config/forbidden-patterns.toml
   [hook "forbidden-patterns-pre-commit"]
       event = pre-commit
       command = ~/.cargo/bin/forbidden-patterns-git-hook pre-commit
   [hook "forbidden-patterns-commit-msg"]
       event = commit-msg
       command = ~/.cargo/bin/forbidden-patterns-git-hook commit-msg
   ```

3. For one repository, include the file there:

   ```shell
   git config --add include.path '~/.config/forbidden-patterns.gitconfig'
   ```

   For every repository whose git directory lies in a folder, also those that you clone later, add this to your global git config instead:

   ```ini
   [includeIf "gitdir:~/projects/"]
       path = ~/.config/forbidden-patterns.gitconfig
   ```

   Keep the slash at the end of the folder. Without it, the include covers nothing below the folder.

4. Check in a repository that both hooks are active. The commands print `forbidden-patterns-pre-commit` and `forbidden-patterns-commit-msg`. An older git answers with an error.

   ```shell
   git hook list pre-commit
   git hook list commit-msg
   ```

The worktrees of a repository are covered too. The include for a folder does not cover a worktree there of a repository from elsewhere, because a worktree follows its main repository. The hook files of a repository still run, after these hooks, so a change that they make is not checked.

To switch both hooks off in one repository, run this there:

```shell
git config hook.forbidden-patterns-pre-commit.enabled false
git config hook.forbidden-patterns-commit-msg.enabled false
```

## Set it up with hook files

This also works with a git older than 2.54.

1. Write the patterns file and tell git where it is: `git config --global hooks.forbiddenPatternsFile '~/.config/forbidden-patterns.toml'`.
2. Add the two files below to a tracked directory, for example `scripts/hooks`, and make them executable.
3. Run `git config core.hooksPath scripts/hooks` in every clone.

`pre-commit`:

```sh
#!/bin/sh
PATH="${PATH:+$PATH:}$HOME/.local/bin:$HOME/.cargo/bin" forbidden-patterns-git-hook pre-commit "$@" || { s=$?; [ "$s" -ne 127 ] || echo "pre-commit: forbidden-patterns-git-hook is not installed or not on the PATH. The commit is refused." >&2; exit "$s"; }
```

`commit-msg`:

```sh
#!/bin/sh
PATH="${PATH:+$PATH:}$HOME/.local/bin:$HOME/.cargo/bin" forbidden-patterns-git-hook commit-msg "$@" || { s=$?; [ "$s" -ne 127 ] || echo "commit-msg: forbidden-patterns-git-hook is not installed or not on the PATH. The commit is refused." >&2; exit "$s"; }
```

## What to know about both ways

**A clone that has none of these settings is not guarded, and nothing reports it.** git copies no settings with a clone. Only the include for a folder covers new clones.

The hook refuses every commit when something is wrong: no setting, no file, a mistake in the file, a git call that fails. To check a new patterns file, run `forbidden-patterns-git-hook pre-commit` with nothing staged.

## The patterns file

The file is [TOML](https://toml.io), whatever its name is. It holds groups of patterns:

```toml
[groups.everywhere]
patterns = ['initech\.example']

[groups.acme]
allowed_in = ["~/projects/acme"]
patterns = [
  '\bacme\b',
  'acme-[0-9]+',
]
```

`allowed_in` is for names that are fine in one group of repositories and not in others. The group does not apply to a repository that lies in one of these folders. Without `allowed_in`, it applies everywhere.

- A folder starts with `/` or `~/`. One that does not exist changes nothing.
- Everything below the folder counts, also a public project that you clone or add as a submodule there.
- A worktree in another place follows its main repository, and a submodule its parent.
- Write a pattern in single quotes. In double quotes, TOML reads `\b` as a backspace, and the hook refuses the pattern.
- A mistake in any group blocks every commit, also where the group does not apply. An unknown key is a mistake too.
- The messages show the name of a group, but never a pattern.

## Patterns

A pattern is a GNU extended regular expression, as `grep -E` reads it. Upper and lower case are the same. The hook accepts a part of that syntax:

- letters, digits and other characters, also outside ASCII, and a backslash before punctuation, but no invisible character such as a zero-width space
- `.`, `\w`, `\W`, `\s`, `\S`
- brackets, also negated, with single ASCII characters, POSIX classes such as `[[:digit:]]`, and ranges within `a-z`, `A-Z` or `0-9`
- `*`, `+`, `?`, `{2}`, `{2,}`, `{2,5}`, `{,5}` after one character or bracket, with counts up to 1000
- alternatives with `|`, also in parentheses, but no parentheses inside others and no repetition after them
- `^` at the start and `$` at the end of the pattern or of an alternative, also in parentheses that stand there: `(^|[^a-z])foo`, `foo([^a-z]|$)`
- `\b` at the start or the end of the pattern or of an alternative outside parentheses, beside a letter, a digit or `_`

The hook refuses everything else and every pattern that matches each line. It then prints the line number and the reason.

An accepted pattern finds every line that `grep -aiE` finds. This is tested against GNU grep 3.11 in the locales `en_US.UTF-8`, `cs_CZ.UTF-8` and `C`. It sometimes finds more: `[a-z]`, `[0-9]`, `\w` and `\s` also match every character outside ASCII, and `\b` always holds beside one. `[[:digit:]]` is exact. In a line with NUL bytes, a pattern matches with them or without them.

## What it checks

- **Added lines** of the staged change, as they are in the file and as your diff and textconv drivers show them.
- **New paths:** added files and the targets of renames. `^` and `$` stand for the start and the end of a file or directory name. A directory that the last commit already has is not checked again.
- **The commit message.** The hook skips comment lines when git removes them.

A merge commit that you make after a conflict adds everything that the other branch brings. An old match on that branch blocks it.

What it does not check:

- binary files. git also takes a file for binary when it has the attribute `-diff`, which lock files and generated files often have, or when it is larger than `core.bigFileThreshold`, 512 MB by default.
- the content behind Git LFS pointers
- the content of a file that a commit renames or copies without a change
- names of branches, tags and authors, and the message of a tag
- a name that is split over two lines
- commits for which git runs neither hook: `git commit --no-verify`, `git am`, `git revert`, and the picks of a rebase or a clean cherry-pick. A merge without conflicts runs only `commit-msg`.
- comment lines in an edited message when you give `--cleanup=verbatim`, `whitespace` or `scissors` on the command line. With `commit.cleanup` in the config they are checked.

With `git commit -v` or `commit.verbose`, the message file also holds the diff of the commit, with its removed and unchanged lines. The hook searches them too, so even a commit that removes a matching name is blocked until you make it without `-v`, or with `--no-verbose`.

## Allow a directory

If the name of a new directory matches but may be public, name it for one commit, with its path from the root of the repository:

```shell
FORBIDDEN_PATTERNS_ALLOW_DIR=docs/acme git commit
```

The hook then treats the directory and its parents as if the last commit had them. The content of the files, the names below the directory and the message are checked as always. The next commit does not need the variable, because the directory is published.

A person decides this. A coding agent must never set the variable; it has to ask.

## Speed

Both hooks together add about 4 ms to a small commit with 10 patterns, and about 13 ms with 100. The time grows with the number of patterns, because each run builds the search again. For a large commit most of the time is git's own diff. The program reads long lines in pieces, so its memory does not grow with the commit.

## Development

See [AGENTS.md](AGENTS.md) for the structure, the commands and the proof against grep.

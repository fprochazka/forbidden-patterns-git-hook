#!/usr/bin/env python3
"""Real `git commit`, `git merge` and others through the hook files of the README."""
import re

from common import *

C = Checks("commits")
PATTERNS = "qvornak\n\\bzubat\\b\n"
CUT = " ------------------------ >8 ------------------------"
with open(ROOT + "/README.md") as f:
    HOOKS = re.findall(r"```sh\n(#!/bin/sh\n.*?)```", f.read(), re.S)
C.eq("the README has both hook files", [" pre-commit " in HOOKS[0], " commit-msg " in HOOKS[-1], len(HOOKS)], [True, True, 2])


def executable(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as f:
        f.write(text)
    os.chmod(path, 0o755)
    return path


def new(name, patterns=PATTERNS):
    """A repository with the hook files and one commit. The program is found in ~/.cargo/bin only, not on the short PATH."""
    r = Repo(f"{C.work}/{name}", patterns)
    r.commit({"f": b"1\n2\n3\n"})
    for hook, text in zip(("pre-commit", "commit-msg"), HOOKS):
        executable(f"{r.path}/.git/hooks/{hook}", text)
    r.home = {"HOME": f"{C.work}/home"}
    return r


os.makedirs(C.work + "/home/.cargo/bin")
os.symlink(HOOK, C.work + "/home/.cargo/bin/forbidden-patterns-git-hook")
serial = 0


def go(repo, name, passes, *args, shows=b"", editor=None, change=True, extra=None, cwd=None, message=None):
    """Runs git. A commit that is expected to pass has to exist afterwards, one that is not has to be absent."""
    global serial
    serial += 1
    if change:
        repo.stage({"clean": b"%d\n" % serial})
    env = {**repo.home, **({"GIT_EDITOR": executable(f"{C.work}/editor{serial}", "#!/bin/sh\n" + editor)} if editor else {}), **(extra or {})}
    before = repo.head()
    p = repo.git(*args, check=False, extra=env, cwd=cwd)
    passed = repo.head() != before
    C.ok(f"{name}: {'passes' if passes else 'is blocked'}", passed == passes == (p.returncode == 0) and shows in p.stderr, (p.returncode, p.stderr))
    if message is not None and passed:
        C.eq(f"{name}: the message", repo.git("log", "-1", "--format=%B").stdout.strip(b"\n"), raw(message))
    if passed != passes:
        repo.git("reset", "-q", "--hard", before.decode().strip())


# --- content and paths
r = new("content")
COMMIT = ("commit", "-q", "-m", "message")
r.stage({"a": b"zubat\n"})
go(r, "a name", False, *COMMIT, shows=b"in a:1: zubat")
r.stage({"a": b"1\n2\n3\n"})
go(r, "clean", True, *COMMIT)
r.write({"a": b"1\nqvornak\n3\n"})
go(r, "commit -a", False, *COMMIT, "-a", shows=b"a:2", change=False)
r.write({"a": b"1\nfine\n3\nqvornak\n", "b": b"x\n"})
r.git("add", "b")
go(r, "commit of one path", False, *COMMIT, "--", "a", shows=b"a:4", change=False)
go(r, "commit of another path", True, *COMMIT, "--", "b", change=False)
r.git("checkout", "-q", "--", "a")
r.stage({"d/e": b"qvornak\n"})
go(r, "from a subdirectory", False, *COMMIT, cwd=r.path + "/d", shows=b"d/e:1")
r.stage({"d/e": b"x\n"})
go(r, "from a subdirectory", True, *COMMIT, cwd=r.path + "/d")
r.stage({"a": b"++ zubat\n"})
go(r, "amend", False, *COMMIT, "--amend", shows=b"a:1")
r.stage({"a": b"4\n"})
go(r, "amend", True, *COMMIT, "--amend")
go(r, "an empty commit", True, *COMMIT, "--allow-empty", change=False)
r.git("worktree", "add", "-q", r.path + "-tree", "-b", "tree")
tree = Repo.__new__(Repo)
tree.path, tree.patterns, tree.home = r.path + "-tree", r.patterns, r.home
tree.stage({"w": b"zubat\n"})
go(tree, "a linked worktree", False, *COMMIT, shows=b"w:1")
tree.stage({"w": b"ok\n"})
go(tree, "a linked worktree", True, *COMMIT)
r.stage({"zubat/a": b"x\n"})
go(r, "a new directory", False, *COMMIT, shows=b"in the path zubat/a")
go(r, "a new directory with a name in the content of another file", False, *COMMIT, extra={"FORBIDDEN_PATTERNS_ALLOW_DIR": "docs"}, shows=b"in the path zubat/a")
go(r, "a new directory that is allowed, with a name in the message", False, "commit", "-q", "-m", "qvornak", extra={"FORBIDDEN_PATTERNS_ALLOW_DIR": "zubat"}, shows=b"on line 1: qvornak")
go(r, "a new directory that is allowed", True, *COMMIT, extra={"FORBIDDEN_PATTERNS_ALLOW_DIR": "zubat"})
r.stage({"zubat/b": b"x\n"})
go(r, "the directory is published now", True, *COMMIT)
first = Repo(C.work + "/first", PATTERNS)
first.home = r.home
for hook, text in zip(("pre-commit", "commit-msg"), HOOKS):
    executable(f"{first.path}/.git/hooks/{hook}", text)
first.stage({"qvornak": b"zubat\n"})
go(first, "the first commit", False, *COMMIT, shows=b"in qvornak:1: zubat")
first.stage({"qvornak": None, "a": b"x\n"})
go(first, "the first commit", True, *COMMIT)

# --- messages without an editor: git keeps every line, so every line is checked
r = new("message")
go(r, "-m", False, "commit", "-q", "-m", "a Zubat", shows=b"commit-msg: forbidden identifier on line 1: a Zubat\ncommit-msg: 1 message line(s) match a forbidden pattern. Reword the message.\n")
go(r, "-m with a comment line", False, "commit", "-q", "-m", "#qvornak", shows=b"line 1")
go(r, "a cut line in -m", False, "commit", "-q", "-m", f"a\n\n#{CUT}\nqvornak", shows=b"line 4")
go(r, "a cut line in -m with -v", False, "commit", "-q", "-v", "-m", f"a\n\n#{CUT}\nqvornak", shows=b"line 4")
with open(C.work + "/text", "wb") as f:
    f.write(b"subject\n\nlast line qvornak")
go(r, "-F, a last line without a newline", False, "commit", "-q", "--cleanup=verbatim", "-F", C.work + "/text", shows=b"line 3")
for mode in ("strip", "whitespace", "verbatim", "scissors", "default"):
    go(r, f"-m, --cleanup={mode}", False, "commit", "-q", f"--cleanup={mode}", "-m", "a\n\n# zubat", shows=b"line 3")
go(r, "-m, clean", True, "commit", "-q", "-m", "# clean", message="# clean")
go(r, "--amend --no-edit", True, "commit", "-q", "--amend", "--no-edit", message="# clean")
go(r, "--fixup", True, "commit", "-q", "--fixup", "HEAD", message="fixup! # clean")
r.commit(message="an old zubat")
go(r, "--amend --no-edit of an old message", False, "commit", "-q", "--amend", "--no-edit", shows=b"line 1")
go(r, "-C of an old message", False, "commit", "-q", "-C", "HEAD", shows=b"line 1")

# --- messages from an editor
r = new("editor")
r.git("checkout", "-q", "-b", "qvornak-branch")  # git writes the name of the branch into the template
r.commit({"zubat/a": b"x\n", "old": b"1\nqvornak\n3\nkeep zubat\n5\n6\n7\n8\n"})
TYPED = "sed -i '1i{}' \"$1\"\n"
E = ("commit", "-q")
go(r, "a branch name in the template", True, *E, editor=TYPED.format("typed"), message="typed")
go(r, "a typed line", False, *E, editor=TYPED.format("a qvornak"), shows=b"line 1: a qvornak")
go(r, "a typed comment, which git removes", True, *E, editor=TYPED.format("typed\\n# zubat"), message="typed")
go(r, "a comment with a space before it", False, *E, editor=TYPED.format("typed\\n # zubat"), shows=b"line 2")
go(r, "text below a typed cut line, which git keeps", False, *E, editor=TYPED.format(f"typed\\n#{CUT}\\nzubat"), shows=b"line 3: zubat\n")
go(r, "a line appended at the end", False, *E, editor=TYPED.format("typed") + "printf zubat >>\"$1\"\n", shows=b": zubat\n")
go(r, "-m -e", True, *E, "-m", "given", "-e", editor=TYPED.format("typed"), message="typed\ngiven")
go(r, "GIT_EDITOR=: from the user", False, *E, "-m", "a\n\n# zubat", "-e", extra={"GIT_EDITOR": ":"}, shows=b"line 3")
go(r, "--amend", True, *E, "--amend", editor=TYPED.format("again"), message="again\ntyped\ngiven")
go(r, "-c", True, *E, "-c", "HEAD", editor=TYPED.format("copy"))
for mode in ("default", "strip"):
    go(r, f"commit.cleanup={mode}", True, "-c", f"commit.cleanup={mode}", *E, editor=TYPED.format("typed"), message="typed")
for mode in ("whitespace", "verbatim", "scissors"):
    go(r, f"commit.cleanup={mode} keeps comments, so they are checked", False, "-c", f"commit.cleanup={mode}", *E, editor=TYPED.format("typed\\n# zubat"), shows=b"line 2: # zubat")
SEMICOLON = "sed -i '1i typed\\n;zubat' \"$1\"\n"
HASH = "sed -i '1i typed\\n#zubat' \"$1\"\n"
for key in ("core.commentChar", "core.commentString"):
    go(r, f"{key}=;", True, "-c", key + "=;", *E, editor=SEMICOLON, message="typed")
    go(r, f"{key}=;, a line that starts with #", False, "-c", key + "=;", *E, editor=HASH, shows=b"line 2: #zubat")
go(r, "a long comment string", True, "-c", "core.commentString=//x", *E, editor="sed -i '1i typed\\n//x zubat' \"$1\"\n", message="typed")
go(r, "the later comment key counts", True, "-c", "core.commentString=%", "-c", "core.commentChar=;", *E, editor=SEMICOLON, message="typed")
go(r, "the later comment key counts, the other way round", False, "-c", "core.commentChar=;", "-c", "core.commentString=%", *E, editor=SEMICOLON, shows=b"line 2: ;zubat")
go(r, "core.commentChar=auto: every line is checked", False, "-c", "core.commentChar=auto", *E, editor=TYPED.format("typed"), shows=b"qvornak-branch")

# --- commit -v: git puts the diff below the cut line and removes it after the hook
r = new("verbose")
OLD = b"1\nqvornak\n3\nkeep zubat\n5\n6\n7\nfunction zubat() {\n" + b"9\n" * 9
r.commit({"zubat/a": b"1\n", "old": OLD})
CHANGES = {
    "a removed name": {"old": OLD.replace(b"qvornak\n", b"")}, "a name in the context": {"old": OLD.replace(b"qvornak\n", b"").replace(b"5\n", b"five\n")},
    "a name in a hunk header": {"old": OLD.replace(b"qvornak\n", b"").replace(b"5\n", b"five\n") + b"end\n"}, "a name in a path": {"zubat/a": b"2\n"}, "a removed file": {"zubat/a": None},
}
for name, change in CHANGES.items():
    r.stage(change)
    for config in ("diff.noprefix=true", "diff.mnemonicPrefix=true", "diff.context=1"):
        go(r, f"-v, {name}, {config}", False, "-c", config, *E, "-v", editor=TYPED.format("a zubat"), shows=b"commit-msg: 1 message line(s)", change=False)
    go(r, f"-v, {name}", True, *E, "-v", editor=TYPED.format("typed"), message="typed", change=False)
    go(r, f"-v --amend, {name}", True, *E, "-v", "--amend", editor=TYPED.format("again"), message="again\ntyped", change=False)
r.stage({"old": b"1\n"})
go(r, "commit.verbose=true, commit -a", True, "-c", "commit.verbose=true", *E, "-a", editor=TYPED.format("typed"), message="typed")
r.commit({"old": OLD})
r.write({"old": b"1\n"})
go(r, "-v with a path", True, *E, "-v", "--", "old", editor=TYPED.format("typed"), message="typed", change=False)
r.commit({"old": OLD})
r.stage({"old": b"1\n"})
go(r, "-v and a typed line below the cut line", False, *E, "-v", editor=TYPED.format("typed") + "echo 'my zubat' >>\"$1\"\n", shows=b"my zubat\ncommit-msg: 1 message line(s) match a forbidden pattern. Reword the message.\ncommit-msg: some of them stand below the cut line", change=False)
go(r, "no -v, a typed line of the diff above the cut line", False, *E, editor=TYPED.format("-qvornak"), shows=b"line 1: -qvornak", change=False)
r.commit({"old": OLD})
r.stage({"old": b"1\n"})
r.write({"old": b"1\nunstaged zubat\n"})
go(r, "-vv shows unstaged text, which is in no commit", False, *E, "-vv", editor=TYPED.format("typed"), shows=b"unstaged zubat\ncommit-msg: 1 message line(s)", change=False)
r.git("checkout", "-q", "--", "old")

# --- other commands that run commit-msg
r = new("merge")
r.git("checkout", "-q", "-b", "side")
r.commit({"s": b"s\n", "f": b"side\n"})
r.git("checkout", "-q", "main")
r.commit({"g": b"g\n"})
go(r, "merge -m", False, "merge", "-q", "--no-ff", "-m", "zubat", "side", shows=b"line 1: zubat", change=False)
r.git("merge", "--abort", check=False)
go(r, "merge", True, "merge", "-q", "--no-ff", "--no-edit", "side", change=False)
r.git("reset", "-q", "--hard", "HEAD~1")
r.git("branch", "zubat-side", "side")
go(r, "merge of a branch whose name matches", False, "merge", "-q", "--no-ff", "--no-edit", "zubat-side", shows=b"line 1: Merge branch 'zubat-side'", change=False)
r.git("merge", "--abort", check=False)
r.commit({"f": b"main\n"})
r.git("merge", "-q", "side", check=False)
r.stage({"f": b"zubat\n"})
go(r, "a merge with a conflict", False, *E, "--no-edit", shows=b"in f:1: zubat")
r.stage({"f": b"both\n"})
go(r, "a merge with a conflict", True, *E, "--no-edit")
r.git("checkout", "-q", "-b", "words")
r.commit({"w": b"1\n"}, "one")
r.commit({"w": b"2\n"}, "two")
go(r, "rebase -i with reword", True, "rebase", "-q", "-i", "HEAD~2", editor=TYPED.format("new words"), extra={"GIT_SEQUENCE_EDITOR": "sed -i '2s/^pick/reword/'"}, change=False)

# --- the hook file without the program, or with one that is killed
r = new("missing")
os.makedirs(C.work + "/empty")
NOT_INSTALLED = b"forbidden-patterns-git-hook is not installed or not on the PATH. The commit is refused.\n"
go(r, "the program is missing", False, *COMMIT, extra={"HOME": C.work + "/empty"}, shows=b"pre-commit: " + NOT_INSTALLED)
os.unlink(r.path + "/.git/hooks/pre-commit")
go(r, "the program is missing for commit-msg", False, *COMMIT, extra={"HOME": C.work + "/empty"}, shows=b"commit-msg: " + NOT_INSTALLED)
r = new("killed")
executable(C.work + "/killed/.local/bin/forbidden-patterns-git-hook", "#!/bin/sh\nkill -KILL $$\n")
go(r, "the program is killed", False, *COMMIT, extra={"HOME": C.work + "/killed"})
r = new("refused", "(a)\\1\n")
go(r, "a refused pattern", False, *COMMIT, shows=b"it has a back-reference")
os.unlink(r.path + "/.git/hooks/pre-commit")
go(r, "a refused pattern for commit-msg", False, *COMMIT, shows=b"commit-msg: the pattern on line 1 of the forbidden-patterns file cannot be used: it has a back-reference.\ncommit-msg: checking the message failed, refusing the commit.\n")
r.set_patterns("")
go(r, "no patterns for commit-msg", False, *COMMIT, shows=b"commit-msg: the forbidden-patterns file holds no patterns, refusing to check the message.\n")
r.git("config", "--unset", "hooks.forbiddenPatternsFile")
go(r, "no setting for commit-msg", False, *COMMIT, shows=b"commit-msg: no forbidden-patterns file, refusing to check the message.\n")
C.finish()

#!/usr/bin/env python3
"""Breaks one git call at a time. Every broken run has to block and to print a line, on a clean change too."""
from common import *

C = Checks("failures")
PATTERNS = "qvornak\nzubat\n^fenwyck"
# More than a pipe holds, so that git is still writing when something breaks.
filler = b"".join(b"line %d of some text that is only here to fill the pipes\n" % i for i in range(12_000))
clean, dirty = Repo(C.work + "/clean", PATTERNS), Repo(C.work + "/dirty", PATTERNS)
clean.stage({"a": filler})
dirty.stage({"a": filler + b"zubat\n", "b": b"qvornak\n"})
named = Repo(C.work + "/named", PATTERNS)  # only here pre-commit asks for the directories of HEAD
named.commit({"qvornak/a": b"x\n"})
named.stage({"qvornak/b": b"x\n"})
SAVE = 'out=$(mktemp); /usr/bin/git "$@" >"$out"; size=$(stat -c %s "$out"); '
HOW = {
    "exits 1 before its output": "exit 1", "exits 128 before its output": "exit 128", "is killed before its output": "kill -KILL $$", "closes its output and fails": "exec >&-; exit 9",
    "exits 1 after half": SAVE + 'head -c $((size / 2)) "$out"; exit 1', "is killed after half": SAVE + 'head -c $((size / 2)) "$out"; kill -KILL $$', "is terminated after half": SAVE + 'head -c $((size / 2)) "$out"; kill -TERM $$',
    "exits 3 after all": '/usr/bin/git "$@"; exit 3', "is killed after all": '/usr/bin/git "$@"; kill -KILL $$',
}
CALLS = {"config": "--path", "raw diff": "--no-textconv", "driver diff": "--dst-prefix=b/", "names": "--name-only"}


def fake(how, option, but=" "):
    """A PATH on which the git call with this option breaks."""
    d = tempfile.mkdtemp(dir=C.work)
    with open(d + "/git", "w") as f:
        f.write(f'#!/bin/bash\nexport TMPDIR={d}\ncase " $* " in *" {but} "*) ;; *" {option} "*) : >{d}/hit; {how} ;; esac\nexec /usr/bin/git "$@"\n')
    os.chmod(d + "/git", 0o755)
    return d


def broken(name, repo, how, option, but=" ", args=(), want=b"refusing "):
    d = fake(how, option, but)
    code, out, err = repo.run(*args, extra={"PATH": d + ":/usr/bin:/bin"})
    C.ok(name, os.path.exists(d + "/hit") and code == 1 and not out and want in err, (code, out, err))
    return err


for call, option in CALLS.items():
    for label, how in HOW.items():
        for repo in (clean, dirty):
            broken(f"{call} {label}, {repo.path[-5:]}", repo, how, option, but="--no-textconv" if call == "driver diff" else " ")
broken("config prints nothing", clean, "exit 0", "--path", want=b"no forbidden-patterns file")
for label, how in HOW.items():
    d = fake(how, "ls-tree")
    C.eq(f"ls-tree {label}: no directory counts as published", named.run(extra={"PATH": d + ":/usr/bin:/bin"}), blocked(paths=["qvornak/b"]))
C.eq("ls-tree works", named.run(), blocked())

# --- the question where the repository lies, which matters only to a file with folders
grouped = Repo(C.work + "/grouped", "")
grouped.git("config", "hooks.forbiddenPatternsFile", C.work + "/grouped.toml")
grouped.stage({"a": b"qvornak\n"})
for folders in ("", f"allowed_in = ['{C.work}/grouped']\n"):
    with open(C.work + "/grouped.toml", "w") as f:
        f.write(f"[groups.all]\n{folders}patterns = ['qvornak']\n")
    if folders:
        C.eq("git rev-parse works", grouped.run(), blocked())
        for label, how in HOW.items():
            broken(f"git rev-parse {label}", grouped, how, "--git-common-dir", want=b"git rev-parse failed")
        broken("git rev-parse prints nothing", grouped, "exit 0", "--git-common-dir", want=b"git rev-parse failed")
        broken("git rev-parse names a directory that does not exist: every group stays on", grouped, "echo /nonexistent/x; exit 0", "--git-common-dir", want=b"in a:1: qvornak")
    else:
        broken("git rev-parse fails and no group has a folder: nobody needs the answer", grouped, "exit 1", "--git-common-dir", want=b"in a:1: qvornak")

# --- a diff that is cut or damaged although git reports success
CUT = {
    "ends inside a hunk": SAVE + 'head -c 5000 "$out"; exit 0', "ends at a line border inside a hunk": SAVE + 'head -n 50 "$out"; exit 0', "has an unreadable hunk header": "/usr/bin/git \"$@\" | sed 's/^@@ .*/@@ -x +y @@/'; exit 0",
    "has a strange line in a hunk": "/usr/bin/git \"$@\" | sed 's/^+line 7 /?line 7 /'; exit 0", "lost a line of a hunk": "/usr/bin/git \"$@\" | sed '/^+line 7 /d'; exit 0",
}
for call in ("raw diff", "driver diff"):
    for label, how in CUT.items():
        broken(f"the {call} {label}", clean, how, CALLS[call], but="--no-textconv" if call == "driver diff" else " ")

# --- commit-msg
message = C.work + "/message"
with open(message, "wb") as f:
    f.write(b"a clean message\n")
for label, how in HOW.items():
    broken(f"commit-msg: the setting {label}", clean, how, "--path", args=("commit-msg", message))
    if "exits 1" not in label:  # git config returns 1 when no key matches
        broken(f"commit-msg: the comment settings {label}", clean, how, "--get-regexp", args=("commit-msg", message))
broken("commit-msg: the comment settings exit 1 with output", clean, "echo core.commentchar; exit 1", "--get-regexp", args=("commit-msg", message))
C.eq("commit-msg: a clean message", clean.run("commit-msg", message), (0, b"", b""))
C.eq("commit-msg: no message file", clean.run("commit-msg", "/nonexistent"), (1, b"", b"commit-msg: no commit message file passed.\n"))
C.eq("commit-msg: a directory", clean.run("commit-msg", C.work), (1, b"", b"commit-msg: no commit message file passed.\n"))
os.chmod(message, 0)
C.ok("commit-msg: a message that cannot be read", (lambda p: p[0] == 1 and p[2].endswith(b"commit-msg: checking the message failed, refusing the commit.\n"))(clean.run("commit-msg", message)))

# --- no git, closed or full stderr, tight limits
empty = tempfile.mkdtemp(dir=C.work)
for args in ((), ("commit-msg", C.work + "/clean/a")):
    p = clean.run(*args, extra={"PATH": empty})
    C.ok(f"no git {args}", p[0] == 1 and b"git cannot be started" in p[2], p)


def shell(command, repo):
    p = subprocess.run(["/bin/bash", "-c", command.replace("HOOK", HOOK)], cwd=repo.path, env=environment(), capture_output=True)
    return p.returncode, p.stdout, p.stderr


for where in ("2>&-", ">&- 2>&-", "<&- >&- 2>&-", "2>/dev/full"):
    C.ok(f"stderr {where}, dirty", shell(f"HOOK pre-commit {where}", dirty)[0] == 1)
    C.ok(f"stderr {where}, refused", shell(f"HOOK pre-comit {where}", dirty)[0] == 1)
passed = set()
for limit in [f"-n {n}" for n in range(3, 24, 2)] + [f"-v {n}" for n in (2000, 4000, 8000, 16_000, 32_000, 64_000, 128_000, 512_000)] + ["-s 64", "-u 1", "-t 0"]:
    C.ok(f"ulimit {limit}, dirty", shell(f"ulimit {limit} && exec HOOK pre-commit", dirty)[0] != 0)
    code, out, err = shell(f"ulimit {limit} && exec HOOK pre-commit", clean)
    C.ok(f"ulimit {limit}, clean: passes only without a message", code != 0 or not out + err, (code, out, err))
    passed.add(code == 0)
C.eq("some limits are tight and some are not", passed, {True, False})

# --- a panic
PANIC = os.environ.get("PANIC_HOOK", ROOT + "/target/panic/release/forbidden-patterns-git-hook")
p = subprocess.run([PANIC, "pre-commit"], cwd=clean.path, env=environment(), capture_output=True)
C.ok("a panic blocks", p.returncode == -6 and b"a panic for the tests" in p.stderr, p)
C.finish()

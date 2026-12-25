#!/usr/bin/env python3
"""Real commits with the hooks in the git config, as the README sets them up, and without any hook file."""
import re
import textwrap

from common import *

VERSION = subprocess.run(["git", "--version"], capture_output=True, text=True, check=True).stdout.split()[2]
if tuple(int(n) for n in VERSION.split(".")[:2]) < (2, 54):
    print(f"SKIPPED config hooks: git {VERSION} is older than 2.54 and has no hooks in the config")
    sys.exit("RED: CI must run these tests" if os.environ.get("CI") else 0)

C = Checks("config hooks")
with open(ROOT + "/README.md") as f:
    README = f.read()
SETTINGS, INCLUDE = (textwrap.dedent(block) for block in re.findall(r" *```ini\n(.*?) *```", README, re.S))
FOR_ONE = re.search(r"git config (--add) (include\.path) '(.*?)'", README).groups()
HOME = C.work + "/home"
PROGRAM = HOME + "/.cargo/bin/forbidden-patterns-git-hook"
os.makedirs(HOME + "/.cargo/bin")
os.makedirs(HOME + "/.config")
os.makedirs(HOME + "/projects")
os.symlink(HOOK, PROGRAM)
for name, text in ((".config/forbidden-patterns.toml", toml("zubat")), (".config/forbidden-patterns.gitconfig", SETTINGS), (".gitconfig", INCLUDE)):
    with open(f"{HOME}/{name}", "w") as f:
        f.write(text)
OK = {"clean": b"x\n"}
NAME = b"in a:1: zubat"
serial = 0


class Clone(Repo):
    """A repository that knows nothing of the program, only the HOME does."""

    def __init__(self, path):
        self.path = path
        self.git("init", "-q", "-b", "main", path, cwd="/")

    def git(self, *args, extra=None, **kwargs):
        return super().git(*args, extra={"HOME": HOME, "GIT_CONFIG_GLOBAL": HOME + "/.gitconfig", **(extra or {})}, **kwargs)


def go(repo, name, passes, *args, files=None, shows=b"", **kwargs):
    global serial
    serial += 1
    repo.stage({"clean": b"%d\n" % serial, **(files or {})})
    before = repo.head()
    p = repo.git("commit", "-q", *(args or ("-m", "message")), check=False, **kwargs)
    C.ok(f"{name}: {'passes' if passes else 'is blocked'}", (repo.head() != before) == passes == (p.returncode == 0) and shows in p.stderr, (p.returncode, p.stderr))
    repo.git("reset", "-q", "--hard", check=False)


def every_check(repo, where):
    go(repo, f"{where}, clean", True)
    go(repo, f"{where}, a name in the content", False, files={"a": b"zubat\n"}, shows=NAME)
    go(repo, f"{where}, a name in a path", False, files={"zubat/a": b"x\n"}, shows=b"in the path zubat/a")
    go(repo, f"{where}, a name in the message", False, "-m", "a zubat", shows=b"commit-msg: forbidden identifier (group \"all\") on line 1: a zubat")
    go(repo, f"{where}, a comment line in -m", False, "-m", "#zubat", shows=b"commit-msg: forbidden identifier (group \"all\") on line 1: #zubat")


inside = Clone(HOME + "/projects/inside")
every_check(inside, "in the folder")
inside.commit({"a": b"1\n", "b": b"1\n"})
inside.write({"a": b"zubat\n"})
before = inside.head()
for args in (["-a"], ["--", "a"]):
    p = inside.git("commit", "-q", "-m", "message", *args, check=False)
    C.ok(f"git commit {args}: is blocked", p.returncode == 1 and NAME in p.stderr and inside.head() == before, p)
inside.write({"b": b"2\n"})
C.ok("git commit <path>, the other file is dirty: passes", inside.git("commit", "-q", "-m", "message", "--", "b", check=False).returncode == 0)
inside.git("reset", "-q", "--hard")
for event in ("pre-commit", "commit-msg"):
    p = inside.git("hook", "list", event)
    C.eq(f"git hook list {event}", p.stdout, b"forbidden-patterns-%s\n" % event.encode())
inside.git("worktree", "add", "-q", C.work + "/tree", "-b", "tree")
tree = Clone.__new__(Clone)
tree.path = C.work + "/tree"
every_check(tree, "in a worktree outside the folder")

outside = Clone(C.work + "/outside")
go(outside, "outside the folder", True, files={"unchecked": b"zubat\n"})
C.ok("outside the folder, git hook list finds nothing", outside.git("hook", "list", "pre-commit", check=False).returncode == 1)
outside.git("config", "include.path", "/another/include")
outside.git("config", *FOR_ONE)
C.eq("the include for one repository keeps another one", outside.git("config", "--get-all", "include.path").stdout.splitlines()[0], b"/another/include")
every_check(outside, "outside the folder, with the include for one repository")

outside.git("config", "core.hooksPath", "own")
outside.commit({"own/pre-commit": b"#!/bin/sh\necho the hook file ran >&2\n"})
os.chmod(outside.path + "/own/pre-commit", 0o755)
outside.commit({})
go(outside, "with a hook file, clean", True, shows=b"the hook file ran")
go(outside, "with a hook file, a name", False, files={"a": b"zubat\n"}, shows=NAME)
SWITCHES = re.findall(r"git config (hook\.\S+\.enabled) false", README)
for switch in SWITCHES:
    outside.git("config", switch, "false")
go(outside, "switched off in one repository", True, "-m", "a zubat", files={"a": b"zubat\n"})
go(inside, "still on in the other one", False, files={"a": b"zubat\n"}, shows=NAME)

os.unlink(PROGRAM)
go(inside, "the program is missing", False)
outside.git("config", SWITCHES[1], "true")
go(outside, "the program is missing for commit-msg", False)
C.finish()

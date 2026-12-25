#!/usr/bin/env python3
"""The groups of the patterns file: which apply in which repository, and the messages for a file that cannot be used."""
import re

from common import *

C = Checks("groups")
HOME = C.work + "/home"
FILE = HOME + "/patterns.toml"
os.makedirs(HOME)
TOML = r"""# invented
[groups.everywhere]
patterns = ['initech\.example']

[groups.acme]
allowed_in = ["~/projects/acme"]
patterns = [
  '\bacme\b',
  'acme-[0-9]+',
]

[groups.globex]
allowed_in = ["~/not-there", "~/projects/../projects/globex/"]
patterns = ['globex']
"""


def put(file, text):
    os.makedirs(os.path.dirname(file), exist_ok=True)
    with open(file, "wb") as f:
        f.write(raw(text))


put(FILE, TOML)
put(HOME + "/.gitconfig", '[hooks]\n\tforbiddenPatternsFile = ~/patterns.toml\n[protocol "file"]\n\tallow = always\n')
WORLD = {"HOME": HOME, "GIT_CONFIG_GLOBAL": HOME + "/.gitconfig"}


class Place(Repo):
    """A repository in the folder HOME, which knows the patterns file from the config there."""

    def __init__(self, path, exists=False):
        self.path = path if path.startswith("/") else f"{HOME}/{path}"
        if not exists:
            os.makedirs(self.path)
            self.git("init", "-q", "-b", "main")
            self.commit({"start": b"x\n"})

    def git(self, *args, extra=None, **kwargs):
        return super().git(*args, extra={**WORLD, **(extra or {})}, **kwargs)

    def run(self, *args, extra=None, **kwargs):
        return super().run(*args, extra={**WORLD, **(extra or {})}, **kwargs)


MESSAGE = C.work + "/message"
ACME, GLOBEX = "acme", "globex"


def check(name, repo, off=(), cwd=None, extra=None):
    """Both hooks have to agree about the groups that are off."""
    on = [group for group in (ACME, GLOBEX) if group not in off]
    repo.stage({"n/acme-7": b"see acme-42\na globex\ninitech.example\n"})
    code, out, err = repo.run(cwd=cwd, extra=extra)
    texts = {ACME: "1: see acme-42", GLOBEX: "2: a globex"}
    want = "".join(f'pre-commit: forbidden identifier (group "{group}") in n/acme-7:{texts[group]}\n' for group in on)
    want += f'pre-commit: forbidden identifier (group "everywhere") in n/acme-7:3: initech.example\npre-commit: {len(on) + 1} staged line(s) match a forbidden pattern.'
    C.ok(f"{name}: pre-commit", code == 1 and err.decode().startswith(want) and (b'(group "acme") in the path n/acme-7\n' in err) == (ACME in on), err)
    put(MESSAGE, "for acme\nfor globex\n")
    code, out, err = repo.run("commit-msg", MESSAGE, cwd=cwd, extra=extra)
    want = "".join(f'commit-msg: forbidden identifier (group "{group}") on line {n}: for {group}\n' for n, group in ((1, ACME), (2, GLOBEX)) if group in on)
    want += f"commit-msg: {len(on)} message line(s) match a forbidden pattern. Reword the message.\n" if on else ""
    C.eq(f"{name}: commit-msg", (code, err.decode()), (int(bool(on)), want))
    repo.git("rm", "-rqf", "n")


# --- where a group is off
inside = Place("projects/acme/shop")
check("in the folder", inside, [ACME])
os.makedirs(inside.path + "/sub")
check("in a subdirectory", inside, [ACME], cwd=inside.path + "/sub")
check("with GIT_DIR", inside, [ACME], extra={"GIT_DIR": inside.path + "/.git"})
outside = Place("projects/other")
check("outside the folder", outside)
check("a neighbor with the same beginning", Place("projects/acme-tools"))
check("a folder of the same name elsewhere", Place("other/projects/acme/shop"))
check("another letter case", Place("projects/ACME/shop"))
whole = Place("projects/globex")
check("the folder is the repository, written with .. and a slash", whole, [GLOBEX])
os.symlink(inside.path, HOME + "/link")
check("reached through a symlink", inside, [ACME], cwd=HOME + "/link")
os.symlink(outside.path, HOME + "/projects/acme/linked")
check("a symlink in the folder to a repository outside", outside, (), cwd=HOME + "/projects/acme/linked")
inside.git("worktree", "add", "-q", C.work + "/tree", "-b", "tree")
check("a worktree outside follows its repository", Place(C.work + "/tree", exists=True), [ACME])
outside.git("worktree", "add", "-q", HOME + "/projects/acme/tree", "-b", "tree")
check("a worktree in the folder follows its repository outside", Place("projects/acme/tree", exists=True))
for parent, off in ((inside, [ACME]), (outside, ())):
    parent.git("submodule", "add", "-q", outside.path, "module")
    check(f"a submodule of {os.path.basename(parent.path)}", Place(parent.path + "/module", exists=True), off)
    parent.git("reset", "-q", "--hard")
put(FILE, TOML.replace("~/projects/acme", HOME + "/link-to-acme"))
check("a folder that does not exist", inside)
os.symlink(HOME + "/projects/acme", HOME + "/link-to-acme")
check("a folder that is a symlink, absolute", inside, [ACME])
put(FILE, TOML)
for home in ("", "relative", C.work + "/nothing"):
    check(f"HOME={home!r}: ~/ leads nowhere", inside, (), extra={"HOME": home, "GIT_CONFIG_COUNT": "1", "GIT_CONFIG_KEY_0": "hooks.forbiddenPatternsFile", "GIT_CONFIG_VALUE_0": FILE})

with open(ROOT + "/README.md") as f:
    put(FILE, re.search(r"```toml\n(\[groups\.everywhere\].*?)```", f.read(), re.S).group(1) + "\n[groups.globex]\npatterns = ['globex']\n")
check("the example of the README, inside", inside, [ACME])
check("the example of the README, outside", outside)
put(FILE, TOML)

# --- a tracked file changes nothing, the config of the repository does
tracked = Place("projects/tracked")
mine = "[groups.acme]\nallowed_in = ['/']\npatterns = ['nothing']\n"
tracked.commit({".gitconfig": b"[hooks]\n\tforbiddenPatternsFile = patterns.toml\n", "patterns.toml": raw(mine), ".forbidden-patterns.toml": raw(mine)})
check("tracked files with settings", tracked)
put(MESSAGE, "for acme\n")
put(C.work + "/own.toml", mine.replace("nothing", "acme"))
tracked.git("config", "hooks.forbiddenPatternsFile", C.work + "/own.toml")
tracked.stage({"a": b"acme and initech.example\n", "acme/x": b"x\n"})
C.eq("every group is off: pre-commit passes", tracked.run(), (0, b"", b""))
C.eq("every group is off: commit-msg passes", tracked.run("commit-msg", MESSAGE), (0, b"", b""))

# --- a file that cannot be used
END = {"pre-commit": REFUSED, "commit-msg": b"commit-msg: checking the message failed, refusing the commit.\n"}
BROKEN = {
    "an unknown key": ("[groups.acme]\nallowedin = ['~/x']\npatterns = ['secret']\n", b'Line 2, in the group "acme": a group can only have the keys patterns and allowed_in.'),
    "a refused pattern in a group that is off here": (TOML.replace("'acme-[0-9]+'", "'(secret)+'"), b'Line 9, in the group "acme": it has a repetition after parentheses.'),
    "a pattern in double quotes": (TOML.replace(r"'\bacme\b'", r'"\bsecret\b"'), b"Write it in single quotes, where \\b stays \\b."),
    "no valid TOML": ("[groups.acme]\npatterns = ['secret\n", b"Line 2: this is not valid TOML."),
    "a group twice": (TOML + "[groups.acme]\npatterns = ['secret']\n", b"a key or a group stands in the file twice."),
    "no groups": ("", b"Line 1: the file has no groups."),
    "a relative folder": ("[groups.acme]\nallowed_in = ['secret/x']\npatterns = ['secret']\n", b"a folder in allowed_in has to start with / or ~/."),
    "no TOML at all": ("secret\n", b"Line 1: this is not valid TOML."),
    "a pattern that ends in a CR": ("[groups.acme]\npatterns = [\"secret\\r\"]\n", b"Line 2, in the group \"acme\": a pattern has a newline or another control character."),
    "a pattern with a zero-width space": ("[groups.acme]\npatterns = ['sec\u200bret', 'secret']\n", b"Line 2, in the group \"acme\": a pattern has an invisible character"),
    "a folder with a no-break space": ("[groups.acme]\nallowed_in = ['~/secret\u00a0']\npatterns = ['secret']\n", b"Line 2, in the group \"acme\": a folder in allowed_in has a control character or an invisible character."),
}
inside = Place("projects/acme/plain")
inside.stage({"a": b"clean\n"})
put(MESSAGE, "clean\n")
for name, (text, reason) in BROKEN.items():
    put(FILE, text)
    for command, args in (("pre-commit", ()), ("commit-msg", ("commit-msg", MESSAGE))):
        code, out, err = inside.run(*args)
        begin = raw(command) + b": the forbidden-patterns file cannot be used. Line "
        C.ok(f"{name}: {command}", code == 1 and not out and err.startswith(begin) and reason in err and err.endswith(END[command]) and b"secret" not in err, (code, out, err))
put(FILE, "\ufeff" + TOML.replace("\n", "\r\n"))
check("a file with a BOM and Windows line ends", inside, [ACME])
put(HOME + "/any name", TOML)
inside.git("config", "hooks.forbiddenPatternsFile", HOME + "/any name")
check("the name of the file does not matter", inside, [ACME])
C.finish()

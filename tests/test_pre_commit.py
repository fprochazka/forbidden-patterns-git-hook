#!/usr/bin/env python3
"""Fixed staged changes, each with the exact messages that pre-commit has to print."""
from common import *

C = Checks("pre-commit")
PATTERNS = "qvornak\n\\bzubat\\b\n^fenwyck\ngrombel$\nžluťák\n(xo|ox)pq\n"
count = 0


def case(name, files=(), hits=(), paths=(), base=None, patterns=PATTERNS, config=(), extra=None, prepare=None, cwd="", refused=None):
    """`refused` is the text that has to stand before the line that refuses the commit. {path} is the path of the repository."""
    global count
    count += 1
    r = Repo(f"{C.work}/{count}", patterns)
    if base is not None:
        r.commit(base)
    if prepare:
        prepare(r)
    if files:
        r.stage(dict(files))
    for key, value in config:
        r.git("config", key, value.replace("{path}", r.path))
    for locale in ("en_US.UTF-8", "C"):
        got = r.run(cwd=os.path.join(r.path, cwd), extra={"LC_ALL": locale, **{k: v.replace("{path}", r.path) for k, v in (extra or {}).items()}})
        if refused is None:
            C.eq(f"{name} [{locale}]", got, blocked(hits, paths))
        else:
            C.ok(f"{name} [{locale}] is refused", got[0] == 1 and not got[1] and got[2].endswith(refused + REFUSED), got)


# --- kinds of changes
case("first, middle and last line of a new file", {"a": lines("qvornak", "x", "a QVORNAK b", "y", "z zubat")}, [("a", 1, "qvornak"), ("a", 3, "a QVORNAK b"), ("a", 5, "z zubat")])
case("a clean change", {"a": lines("nothing", "zubaty", "a fenwyck", "grombel x")})
case("nothing staged", base={"a": lines("qvornak")})
case("an empty file", {"a": b""})
case("the old name stays in the file", {"a": lines("qvornak old", "1", "2 qvornak", "3")}, [("a", 3, "2 qvornak")], base={"a": lines("qvornak old", "1", "2", "3")})
case("a removed line", {"a": lines("x")}, base={"a": lines("x", "qvornak")})
case("a removed file", {"a": None}, base={"a": lines("qvornak"), "b": lines("x")})
case("a pure rename", {"a": None, "b": lines("qvornak", *"123456")}, base={"a": lines("qvornak", *"123456")})
case("a rename with a change", {"a": None, "b": lines(*"123456789", "zubat")}, [("b", 10, "zubat")], base={"a": lines(*"123456789")})
case("a rename with diff.renames=false", {"a": None, "b": lines("qvornak", "1")}, [("b", 1, "qvornak")], base={"a": lines("qvornak", "1")}, config=[("diff.renames", "false")])
case("a mode change", base={"a": lines("qvornak")}, prepare=lambda r: r.git("update-index", "--chmod=+x", "a"))
case("a binary file is not searched", {"a.bin": b"\0qvornak\n", "b": lines("zubat")}, [("b", 1, "zubat")])
case("the target of a symlink", {}, [("l", 1, "qvornak")], base={"x": lines("1")}, prepare=lambda r: (os.symlink("qvornak", r.path + "/l"), r.git("add", "l")))
case("a submodule entry", {}, [("s", 1, "Subproject commit " + "ab" * 20)], base={"x": lines("1")}, patterns="^subproject commit abab",
     prepare=lambda r: r.git("update-index", "--add", "--cacheinfo", "160000," + "ab" * 20 + ",s"))
case("several files", {"a": lines("x", "qvornak"), "d/b": lines("y"), "d/c": lines("1", "2", "zubat")}, [("a", 2, "qvornak"), ("d/c", 3, "zubat")])
case("two patterns on one line are one hit", {"a": lines("qvornak zubat")}, [("a", 1, "qvornak zubat")])
case("hunks of one line", {"a": lines("1", "zubat", "3")}, [("a", 2, "zubat")], base={"a": lines("1", "2", "3")})
case("a hunk that adds nothing before a hit", {"a": lines("2", "3", "4", "5 qvornak")}, [("a", 4, "5 qvornak")], base={"a": lines(*"12345")})
# --- how files are shown
case("a space in the name", {"a b.txt": lines("zubat")}, [("a b.txt", 1, "zubat")])
case("a tab at the end of the name", {"a b\t": lines("zubat")}, [(r'"a b\t"', 1, "zubat")])
case("a name outside ASCII", {"příloha": lines("zubat")}, [(r'"p\305\231\303\255loha"', 1, "zubat")])
case("a name outside ASCII with core.quotePath=false", {"příloha": lines("zubat")}, [("příloha", 1, "zubat")], config=[("core.quotePath", "false")])
case("a newline in the name", {"a\n+++ b/c": lines("zubat")}, [(r'"a\n+++ b/c"', 1, "zubat")])
case("a directory b/", {"b/a": lines("zubat")}, [("b/a", 1, "zubat")], config=[("diff.noprefix", "true")])
# --- content
case("no newline at the end", {"a": b"x\nqvornak"}, [("a", 2, "qvornak")])
case("a newline added at the end", {"a": lines("x", "qvornak")}, [("a", 2, "qvornak")], base={"a": b"x\nqvornak"})
case("a CR belongs to the line", {"a": b"qvornak\r\nzubat\r\nfenwyck\r\ngrombel\r\n"}, [("a", 1, "qvornak\r"), ("a", 2, "zubat\r"), ("a", 3, "fenwyck\r")])
case("invalid UTF-8 around a name", {"a": b"\xffqvornak\xe2\x82\n\x80\nzubat\xff\n"}, [("a", 1, b"\xffqvornak\xe2\x82"), ("a", 3, b"zubat\xff")])
case("a line that ends in a cut-off character", {"a": b"x\xc5\nfenwyck\nzubat\n"}, [("a", 2, "fenwyck"), ("a", 3, "zubat")])
case("control characters", {"a": b"\1\x7fqvornak\x7f\1\n\x1b[31mzubat\n"}, [("a", 1, b"\1\x7fqvornak\x7f\1")])
case("a NUL inside a name, in a file that git calls text", {"a": (b"fill " * 200 + b"\n") * 9 + b"for qvo\0rnak\nzubat\n"}, [("a", 10, "for qvornak"), ("a", 11, "zubat")])
TEXT = (b"fill " * 200 + b"\n") * 9  # git calls a file text when its first 8000 bytes have no NUL
case("a NUL between two words", {"a": TEXT + b"x\0qvornak\nx\0zubat\0x\nxzubat\0\nxzu\0bat\n"}, [("a", 10, "xqvornak"), ("a", 11, "xzubatx")])
case("a NUL where the pattern wants a character", {"a": TEXT + b"xa\0zorbex\nxazorbex\nqvor\0nak\nqvornak\n"}, [("a", 10, "xazorbex"), ("a", 12, "qvornak")], patterns="(^|[^a-z])zorbex\nqvor.nak")
case("a NUL in a line longer than the buffer", {"a": b"a" * 3_000_000 + b"\0zubat\0" + b"b" * 3_000_000 + b"\n"}, [("a", 1, "a" * 1000 + " […]")])
case("a NUL and the attribute diff", {".gitattributes": lines("* diff"), "a": b"qvo\0rnak\n"}, [("a", 1, "qvornak")])
case("letters outside ASCII in the other case", {"a": lines("ŽLUŤÁK", "žluťák")}, [("a", 1, "ŽLUŤÁK"), ("a", 2, "žluťák")])
case("a stray byte counts as a character", {"a": b"q\xffz\nqxz\n"}, [("a", 1, b"q\xffz"), ("a", 2, "qxz")], patterns="q.z")
case("a line longer than the buffer", {"a": b"a " * 2_000_000 + b"qvornak" + b" b" * 2_000_000 + b"\nzubat\n"}, [("a", 1, "a " * 500 + " […]"), ("a", 2, "zubat")])
for size in (0, 1, 2, 7, 8, 9):  # the name around the end of the buffer of 1 MiB, with the + of the diff
    text = b"a" * ((1 << 20) - 1 - size) + b"qvornak"
    case(f"a name {size} bytes before the end of the buffer", {"a": text + b"\nzubat"}, [("a", 1, "a" * 1000 + " […]"), ("a", 2, "zubat")])
# --- lines that look like a diff
LOOK = ["++ qvornak", "++ b/qvornak", "-- qvornak", "@@ -1 +1 @@ qvornak", "+ qvornak", "- qvornak", "\\ qvornak", "diff --git qvornak", " qvornak", "@@ qvornak"]
case("lines that look like a diff", {"a": lines(*LOOK)}, [("a", n, text) for n, text in enumerate(LOOK, 1)])
case("'++ ' in a change", {"a": lines("1", "++ x", "2", "3 zubat")}, [("a", 4, "3 zubat")], base={"a": lines("1", "2", "3")})
case("removed lines that look like a diff", {"a": lines("x", "zubat")}, [("a", 2, "zubat")], base={"a": lines("-- b/q", "++ b/q", "@@ -1 +1 @@", "x")})
case("a name in a hunk header is committed already", {"a": lines("void qvornak() {", *"123456", "new")}, base={"a": lines("void qvornak() {", *"123456")})
# --- patterns
case("^$ finds the blank lines", {"a": lines("x", "", "y", "")}, [("a", 2, ""), ("a", 4, "")], patterns="^$")
case("a pattern that starts with a digit and a colon", {"a": lines("7:x", "7")}, [("a", 1, "7:x")], patterns="7:x")
UNUSABLE = b"pre-commit: the forbidden-patterns file cannot be used. Line "
case("a refused pattern", {"a": lines("clean")}, patterns="qvornak\n(\nzubat", refused=UNUSABLE + b'4, in the group "all": it has a ( without its ).\n')
case("a pattern for every line", {"a": lines("clean")}, patterns="z*", refused=UNUSABLE + b'3, in the group "all": it matches every line.\n')
case("every refused pattern is named", {"a": lines("clean")}, patterns="(a)+\nqvornak\n(a)\\1", refused=UNUSABLE + b'3, in the group "all": it has a repetition after parentheses.\n' + UNUSABLE + b'5, in the group "all": it has a back-reference.\n')
# --- git settings
STANDARD = dict(files={"a": lines("1", "2 qvornak", "3", "4", "5", "6 zubat", "7"), "d/b": lines("zubat")}, base={"a": lines(*"1234567")}, hits=[("a", 2, "2 qvornak"), ("a", 6, "6 zubat"), ("d/b", 1, "zubat")])
for setting in ("diff.noprefix=true", "color.ui=always", "color.diff=always", "diff.colorMoved=zebra", "diff.interHunkContext=9", "diff.context=7", "diff.algorithm=histogram", "diff.wordRegex=.", "diff.relative=true",
                "diff.submodule=log", "diff.wsErrorHighlight=all", "core.pager=false", "pager.diff=false", "diff.renameLimit=1", "diff.mnemonicPrefix=true", "diff.dstPrefix=new/"):
    case(setting, config=[setting.split("=")], **STANDARD)
case("GIT_DIFF_OPTS gives context", extra={"GIT_DIFF_OPTS": "-u5"}, **STANDARD)
case("blank context lines without a space", {"a": lines("", "", "", "zubat")}, [("a", 4, "zubat")], base={"a": lines("", "", "")}, config=[("diff.suppressBlankEmpty", "true")], extra={"GIT_DIFF_OPTS": "-u5"})
case("run in a subdirectory with diff.relative", config=[("diff.relative", "true")], cwd="d", **STANDARD)
case("git diff fails", {"a": lines("clean")}, config=[("diff.orderFile", "/nonexistent/x")], refused=GIT_FAILED)


def driver(text):
    def write(r):
        with open(r.path + ".driver", "w") as f:
            f.write("#!/bin/sh\n" + text)
        os.chmod(r.path + ".driver", 0o755)
    return write


HIDE = driver("echo nothing to see\n")
case("diff.external hides the text", config=[("diff.external", "{path}.driver")], prepare=HIDE, **STANDARD)
case("GIT_EXTERNAL_DIFF hides the text", extra={"GIT_EXTERNAL_DIFF": "{path}.driver"}, prepare=HIDE, **STANDARD)
case("diff.external fails", {"a": lines("clean")}, config=[("diff.external", "false")], refused=GIT_FAILED)
case("diff.external shows a name in a binary file", {"a": b"\0packed"}, [("x", 2, "two zubat")], config=[("diff.external", "{path}.driver")],
     prepare=driver("echo '--- a/x'; echo '+++ b/x'; echo '@@ -0,0 +1,2 @@'; echo '+one'; echo '+two zubat'\n"))
case("diff.external shows a name outside a hunk", {"a": b"\0packed"}, [("x", 1, "two zubat")], config=[("diff.external", "{path}.driver")], prepare=driver("echo '+++ b/x'; echo '+two zubat'\n"))
TEXTCONV = {".gitattributes": lines("a diff=foo")}
case("textconv shows a name in a binary file", {**TEXTCONV, "a": b"\0packed\n"}, [("a", 1, "zubat")], config=[("diff.foo.textconv", "echo zubat;:")])
case("textconv hides the text", {**TEXTCONV, "a": lines("zubat")}, [("a", 1, "zubat")], config=[("diff.foo.textconv", "echo x;:")])
case("textconv changes the text", {**TEXTCONV, "a": lines("zubat")}, [("a", 1, "zubat"), ("a", 1, "my zubat")], config=[("diff.foo.textconv", "sed 's/^/my /'")])
case("textconv fails", {**TEXTCONV, "a": lines("clean")}, config=[("diff.foo.textconv", "false")], refused=GIT_FAILED)


def submodule(r):
    sub = Repo(r.path + "-sub", PATTERNS)
    sub.commit({"f": lines("1", "2")})
    r.git("submodule", "add", "-q", sub.path, "sub")
    r.commit()
    sub.commit({"f": lines("1", "2", "zubat")}, "qvornak in a message")
    r.git("-C", "sub", "pull", "-q")
    r.git("add", "sub")


case("diff.submodule=diff", {}, [("sub/f", 3, "zubat")], base={"x": lines("1")}, config=[("diff.submodule", "diff")], prepare=submodule)


def conflict(r):
    r.git("checkout", "-q", "-b", "side")
    r.commit({"a": lines("1", "side zubat"), "s": lines("qvornak")})
    r.git("checkout", "-q", "main")
    r.commit({"a": lines("1", "main")})
    r.git("merge", "-q", "side", check=False)
    r.stage({"a": lines("1", "main", "side zubat")})


case("a merge with a solved conflict", {}, [("a", 3, "side zubat"), ("s", 1, "qvornak")], base={"a": lines("1", "2")}, prepare=conflict)


def other_index(r):
    index = {"GIT_INDEX_FILE": r.path + ".index"}
    r.git("read-tree", "HEAD", extra=index)
    r.write({"n": lines("zubat")})
    r.git("add", "n", extra=index)


case("GIT_INDEX_FILE", {}, [("n", 1, "zubat")], base={"x": lines("1")}, extra={"GIT_INDEX_FILE": "{path}.index"}, prepare=other_index)

# --- new paths
X, SEVEN = lines("x"), lines(*"1234567")
case("a file, and the first commit", {"qvornak.txt": X}, paths=["qvornak.txt"])
case("a directory", {"src/Qvornak/a": X, "src/b": X}, paths=["src/Qvornak/a"], base={"src/c": X})
case("^ and $ stand for the ends of a component", {"a/fenwyck-1/b": X, "a/the-grombel/b": X, "a/x-fenwyck/b": X, "a/grombel-x/b": X}, paths=["a/fenwyck-1/b", "a/the-grombel/b"])
case("a pattern over a slash", {"acme/corp/x": X}, paths=["acme/corp/x"], patterns="acme/corp")
case("the name and the content", {"qvornak": lines("zubat")}, [("qvornak", 1, "zubat")], ["qvornak"])
case("the target of a rename", {"a": None, "qvornak": SEVEN}, paths=["qvornak"], base={"a": SEVEN})
case("the target of a copy", {"a": SEVEN + X, "qvornak": SEVEN}, paths=["qvornak"], base={"a": SEVEN}, config=[("diff.renames", "copies")])
case("the name of a symlink", paths=["qvornak"], prepare=lambda r: (os.symlink("x", r.path + "/qvornak"), r.git("add", "qvornak")))
case("the name of an empty and of a binary file", {"qvornak": b"", "zubat.bin": b"\0"}, paths=["qvornak", "zubat.bin"])
case("a changed file with a published name", {"qvornak": lines("x", "y")}, base={"qvornak": X})
case("a removed file with a published name", {"qvornak": None}, base={"qvornak": X})
case("a file that moves out of a matching directory", {"qvornak/a": None, "b/a": SEVEN}, base={"qvornak/a": SEVEN})
case("names that git quotes", {"žluťák\n\"x": X, b"\xffqvornak\xc5": X, "a\nfenwyck": X}, paths=[r'"a\nfenwyck"', r'"\305\276lu\305\245\303\241k\n\"x"', r'"\377qvornak\305"'])
case("a run in a subdirectory", {"d/qvornak": X, "e/qvornak": X}, paths=["d/qvornak", "e/qvornak"], base={"d/a": X}, cwd="d", config=[("diff.relative", "true")])
case("a new file in a published directory", {"d/qvornak/new": X}, base={"d/qvornak/old": X})
case("a new file in a published directory, run in a subdirectory", {"d/qvornak/new": X}, base={"d/qvornak/old": X}, cwd="d")
case("a new directory below a published one", {"qvornak/zubat/new": X, "qvornak/ok/new": X}, paths=["qvornak/zubat/new"], base={"qvornak/old": X})
case("a name that only starts like a published directory", {"qvornak2/a": X}, paths=["qvornak2/a"], base={"qvornak/a": X})
case("a published file is no published directory", {"qvornak": None, "qvornak/a": X}, paths=["qvornak/a"], base={"qvornak": X})
ALLOW = "FORBIDDEN_PATTERNS_ALLOW_DIR"
for value in ("d/qvornak", "d/qvornak/", "./d/qvornak"):
    case(f"allowed as {value}", {"d/qvornak/a": X, "d/qvornak/s/b": X}, extra={ALLOW: value})
case("an allowed directory still has its content checked", {"qvornak/a": lines("zubat")}, [("qvornak/a", 1, "zubat")], extra={ALLOW: "qvornak"})
case("an allowed directory covers nothing else", {"qvornak/zubat/a": X, "x/qvornak/a": X, "qvornak-2": X}, paths=["qvornak-2", "qvornak/zubat/a", "x/qvornak/a"], extra={ALLOW: "qvornak"})
for value in ("", "/", ".", "..", "qvornak/other/deeper", "/qvornak"):
    covered = value.startswith("qvornak/")
    case(f"allowed as {value!r}", {"qvornak/a": X}, paths=[] if covered else ["qvornak/a"], extra={ALLOW: value})
case("the whole path matches", {"a/b": X}, paths=["a/b"], patterns="^a/b$")

# --- the setting and the patterns file
r = Repo(C.work + "/setting", PATTERNS)
r.stage({"a": lines("clean")})
FORM = b"[groups.everywhere]\npatterns = ['first pattern', 'second pattern']\n"
NO_FILE = b"""pre-commit: no forbidden-patterns file, refusing to check the commit.
pre-commit: write the patterns to a file outside this repo, then run: git config hooks.forbiddenPatternsFile <path to that file>
pre-commit: the file looks like this:
""" + FORM
for name, content, reason in [("an empty file", b"", b"the file has no groups"), ("only comments", b"# a\n\n", b"the file has no groups"), ("something else than TOML", b"qvornak\n", b"this is not valid TOML")]:
    r.set_patterns(content)
    C.eq(name, r.run(), (1, b"", UNUSABLE + b"1: " + reason + b".\npre-commit: the file looks like this:\n" + FORM + REFUSED))
r.set_patterns(PATTERNS)
C.eq("the setting is fine", r.run(), (0, b"", b""))
os.chmod(r.patterns, 0)
C.eq("a file that cannot be read", r.run(), (1, b"", b"pre-commit: the forbidden-patterns file cannot be read: Permission denied (os error 13).\n" + REFUSED))
os.unlink(r.patterns)
C.eq("a missing file", r.run(), (1, b"", NO_FILE))
r.git("config", "hooks.forbiddenPatternsFile", C.work)
C.eq("a directory", r.run(), (1, b"", NO_FILE))
r.git("config", "hooks.forbiddenPatternsFile", "")
C.eq("an empty setting", r.run(), (1, b"", NO_FILE))
r.git("config", "--unset", "hooks.forbiddenPatternsFile")
C.eq("no setting", r.run(), (1, b"", NO_FILE))
with open(C.work + "/home.patterns", "w") as f:
    f.write(toml("zubat"))
r.git("config", "hooks.forbiddenPatternsFile", "~/home.patterns")
r.stage({"a": lines("zubat")})
C.eq("~ stands for the home directory", r.run(extra={"HOME": C.work}), blocked([("a", 1, "zubat")]))
# --- arguments
for args in (["pre-push"], ["pre-commit", "x"], ["commit-msg"], ["commit-msg", "a", "b"], [""], ["--version", "x"], ["groups"], ["pre-push"]):
    C.eq(f"arguments {args}", r.run(*args), (1, b"", b"usage: forbidden-patterns-git-hook pre-commit | commit-msg <message file> | --version\n"))
C.ok("--version", r.run("--version")[::2] == (0, b""), r.run("--version"))
C.finish()

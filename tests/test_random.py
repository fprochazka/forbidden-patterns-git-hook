#!/usr/bin/env python3
"""test_random.py <first seed> <count>: random staged changes, checked against a model that reads the staged files and no diff."""
import random
import re

from common import *

first, count = int(sys.argv[1]), int(sys.argv[2])
C = Checks(f"random {first}")
PATTERNS = ["qvornak", r"\bzubat\b", r"mardok[-_. ]?corp", "žluťák", "^fenwyck", "grombel$", "(xo|ox)pq", "dřím|vlkan"]
PLANTS = ["qvornak", "QvorNak", "zubat", "ZUBAT", "Mardok-Corp", "mardokcorp", "žluťák", "ŽLUŤÁK", "fenwyck", "Grombel", "xopqxo", "OXpq", "dřímal", "Vlkan"]
WORDS = ["", "a", "if (x)", "return 0;", "+", "-", "++", "--", "+++ b/x", "--- a/x", "@@ -1 +1 @@", "\\ No newline at end of file", "příliš", "\t", "  ", "diff --git a/x b/x", "0", "zubaty", "mardo corpus"]
BYTES = [b"\xff", b"\xc5", b"\xe2\x82", b"\x01", b"\x7f", b"\r", b"\x80abc"]
STARTS = [b"", b"", b"", b"++ ", b"++ b/", b"-- ", b"@@ ", b"+", b"-", b" ", b"\\ ", b"@@ -1,3 +5,2 @@ "]
NAMES = ["a.txt", "dir/b.txt", "with space.txt", "příloha č 1.txt", "x/y/z.java", 'quo"te.txt', "tab\there.txt", "-dash", "+++ b", "@@ -1 +1 @@", "qvornak.txt", "d/Zubat/x", "d/zubaty"]


def found(text):
    """The patterns as Python reads them. A byte outside ASCII is a word boundary, as in the program."""
    text = text.decode("utf-8", "surrogateescape")
    return any(re.search(p.replace(r"\b", r"(?a:\b)"), text, re.I) for p in PATTERNS)


def line(r, serial, plant):
    """A line with a planted name is unique through its serial number, so that git has to show it as added."""
    parts = [r.choice(WORDS).encode() for _ in range(r.randint(0, 3))]
    if r.random() < 0.15:
        parts.insert(r.randint(0, len(parts)), r.choice(BYTES))
    text = b" ".join(parts)
    if plant:
        name, tag = r.choice(PLANTS).encode(), b"%d" % serial
        if r.random() < 0.1:
            name = name[:2] + b"\0" + name[2:]
        if r.random() < 0.05:
            name = b"\0" + name + b"\0"
        text = r.choice([name + b" " + text + b" " + tag, tag + b" " + text + b" " + name, tag + b"." + name + r.choice(BYTES + [b"."]), tag + text + b" " + name + b" " + text])
    text = r.choice(STARTS) + text
    if r.random() < 0.02:
        text += b" " + b"long " * r.choice([300, 30_000, 250_000])
    return text.replace(b"\n", b"")


def body(texts, r):
    end = b"\r\n" if r.random() < 0.15 else b"\n"
    return end.join(texts) + (b"" if r.random() < 0.25 or not texts else end)


def split(blob):
    """The lines with their newline, because git shows a line as changed when only its newline changes."""
    return [part for part in re.split(rb"(?<=\n)", blob) if part]


def model(repo, base):
    """The hits and the new paths. A line is added exactly when the old version of its file does not have it."""
    status = repo.git("diff", "--cached", "--name-status", "-z").stdout.split(b"\0")[:-1]
    hits = []
    while status:
        kind, source = status.pop(0), status.pop(0)
        path = status.pop(0) if kind[:1] in b"RC" else source
        if kind == b"D":
            continue
        blob = repo.git("cat-file", "blob", b":" + path).stdout
        if b"\0" in blob[:8000] + b"." + base.get(source, b"")[:8000]:
            continue  # git calls the file binary
        old = set(split(base.get(source, b"")))
        for n, text in enumerate(split(blob), 1):
            shown = text.removesuffix(b"\n").replace(b"\0", b"")
            if text not in old and (found(shown) or found(text.removesuffix(b"\n"))):
                hits.append((quoted(path), n, shown if len(shown) <= 1000 else shown[:1000] + " […]".encode()))
    now = repo.git("ls-files", "-z").stdout.split(b"\0")[:-1]
    known = {name[:at] for name in base for at in range(len(name)) if name[at : at + 1] == b"/"}
    paths = []
    for path in now:
        if path not in base:
            tops = [at for at in range(len(path)) if path[at : at + 1] == b"/" and path[:at] in known]
            new = path[max(tops) + 1 :] if tops else path
            if any(found(part) for part in [new, *new.split(b"/")]):
                paths.append(quoted(path))
    return hits, paths


def quoted(path):
    if path.isascii() and not any(c in path for c in b'"\t\\'):
        return path
    return b'"' + b"".join(b"\\" + bytes([c]) if c in b'"\\' else b"\\t" if c == 9 else b"\\%03o" % c if c > 126 else bytes([c]) for c in path) + b'"'


hits_seen = 0
for seed in range(first, first + count):
    r = random.Random(seed)
    repo = Repo(f"{C.work}/{seed}", "# invented names\n\n" + "\n".join(PATTERNS) + r.choice(["", "\n"]))
    base, serial = {}, 0
    for name in r.sample(NAMES, r.randint(0, 3)):
        base[name.encode()] = [line(r, 1000 * len(base) + i + 1000, r.random() < 0.1) for i in range(r.randint(0, 14))]
    data = {name: body(texts, r) for name, texts in base.items()}
    if data and r.random() < 0.9:
        repo.commit(data)
    else:
        base, data = {}, {}
    change = {}
    for name in list(base):
        texts, x = list(base[name]), r.random()
        if x < 0.25:
            change[name] = None
            if x < 0.1:
                continue
            name = r.choice([name + b".moved", b"new/" + name])
        for _ in range(r.randint(0, 5)):
            serial += 1
            at = r.choice([0, len(texts), r.randint(0, len(texts))])
            if r.random() < 0.25 and texts:
                del texts[min(at, len(texts) - 1)]
            else:
                texts.insert(at, line(r, serial, r.random() < 0.5))
        change[name] = body(texts, r)
    for name in r.sample(NAMES, r.randint(0, 2)):
        if name.encode() not in base:
            texts = [line(r, serial + i + 1, r.random() < 0.3) for i in range(r.randint(0, 10))]
            serial += len(texts)
            change[name.encode()] = body(texts, r)
    if r.random() < 0.15:  # a NUL behind the first 8000 bytes, in a file that git therefore calls text
        change[b"late-nul.txt"] = (b"filler " * 200 + b"\n") * 7 + b"for qvo\0rnak bidden\n"
    if r.random() < 0.1:
        change[b"blob.bin"] = b"\0\1qvornak\nzubat\n"
    repo.stage(change)
    hits, paths = model(repo, data)
    hits_seen += len(hits) + len(paths)
    C.eq(f"seed {seed}", repo.run(extra={"LC_ALL": r.choice(["en_US.UTF-8", "C"])}), blocked(hits, paths))
    shutil.rmtree(repo.path)
C.ok("the changes have hits", hits_seen >= count, hits_seen)
C.finish()

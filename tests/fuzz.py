#!/usr/bin/env python3
"""tests/run.sh python3 tests/fuzz.py <first seed> <cases>: random patterns and lines against GNU grep.

For a pattern that the program accepts, it must find every line that `grep -aiE` finds in each of three locales, and grep
must accept the pattern too. In a line with NUL bytes it must also find what grep finds without them. Build first: cargo build --release --example matching_lines
"""
import cap  # noqa: F401

import collections
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ProcessPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
MATCHER = ROOT + "/target/release/examples/matching_lines"
WORK = ROOT + "/tests/work"
LOCALES = ["en_US.UTF-8", "cs_CZ.UTF-8", "C"]

LITERALS = r"a b c h k s i I K z 1 _ - ž Ž č ß ſ ı İ σ ς é € \. \- \\ \$ \( \[ \{ \* \| \^ \/ # / ] } , = :".split() + ["\u212a", " ", "\\ ", "\r", "\t"]
BRACKETS = r""". [ab] [^a] [a-c] [^a-c] []a] [^]a] [a\] [a-] [-a] [^h] [^c] [ch] [^ch] [c-h] [^[:digit:]] [[:alpha:]] [[:space:]] [^[:alnum:]] [[:upper:]] [[:lower:]] [[:digit:]x]
[[:punct:]] [[:blank:]] [[:cntrl:]] [[:print:]] [[:graph:]] [[:xdigit:]] [k] [^k] [i] [^i] [s] [^s] [A-Z] [0-9] [b-k] [H-S] [3-7] [a-fA-F0-9] [^a-z] [^0-9] [a-zA-Z0-9_] [^a-zA-Z0-9_]
[\d] [\.] [.] [*] [$] [^^] [a^] [[] [a[] \w \W \s \S [^[:space:]] [^\w] [^[:cntrl:]] [^[:upper:]]""".split()
# Syntax that the program refuses, or that belongs elsewhere: it must not accept what grep refuses.
ODD = r"""\B \d \x41 \pL \A \n \1 \2 \` \' { {x a{ a{1 a{1, a{2,1} a{,} (?i) (?:a) * + ? [ [a ( ) \ [[=a=]] [[.a.]] [[:foo:]] [:alpha:] [z-a] [ -~] [!-/] [A-z] [a-Z] [0-z] [+-9] [a-ž] [à-ž] [č] [^ž]
a** a+? a{1}{2} ^* $+ a|*b (*a) (|a) () a||b [a-c-e] [[:alpha:]-z] \b \< \> ^ $ (a)+ (a){2} ((a)) (^a){2,} ^^ $$""".split()
COUNTS = "* + ? {2} {1,2} {,2} {2,} {0} {0,1} {1} {3,5}".split()
TOKENS = [t.encode() for t in "a b c h k s i z A B C H K S I Z ch Ch cH CH aa ab 1 2 _ - . \\ ( ) [ ] { } ^ $ * + ? | # / , = : x d n ž Ž č Č ß ẞ ſ ı İ σ ς Σ é É € ٣ 😀 à".split()]
TOKENS += [c.encode() for c in (" ", "\t", "\r", "\u212a", "\u0301", "\u200d", "\u00a0", "\u2028", "\u203f")]
TOKENS += [b"\0"] * 8 + [b"\xff", b"\xc5", b"\xc3\x28", b"\xed\xa0\x80", b"\xc0\xaf", b"\xf8\x88\x80\x80\x80", b"\xf4\x90\x80\x80", b"\xfc\x84\x80\x80\x80\x80", b"\xfe", b"\xf7\xbf\xbf\xbf", b"\x80", b"\x01", b"\x7f", b"\xe2\x84", b"\xbe"]


def atom(r, in_group, first, last):
    x = r.random()
    if x < (0.01 if in_group else 0.25):
        return group(r, first, last)
    if x < 0.58:
        return r.choice(LITERALS)
    return r.choice(BRACKETS) if x < 0.99 else r.choice(ODD)


def group(r, first, last):
    """Many anchors where the program accepts them: ^ in the first group, $ in the last one. A few elsewhere."""
    start, end = 0.45 if first else 0.01, 0.45 if last else 0.01
    parts = []
    for _ in range(r.randint(1, 3)):
        before, after = "^" * (r.random() < start), "$" * (r.random() < end)
        parts.append(before + ("" if (before or after) and r.random() < 0.5 else sequence(r, True)) + after)
    return "(" + "|".join(parts) + ")" + (r.choice(COUNTS) if r.random() < 0.01 else "")


def sequence(r, in_group=False):
    out, length = "", r.randint(1, 3 if in_group else 4)
    for i in range(length):
        out += atom(r, in_group, i == 0, i == length - 1)
        if not out.endswith(")") and r.random() < 0.22:
            out += r.choice(COUNTS)
    return out


def alternative(r):
    start, end = r.random(), r.random()
    s = sequence(r)
    if start < 0.15:
        s = r"\b" + r.choice(LITERALS[:20]) + s
    elif start < 0.35:
        s = "^" + s
    elif start < 0.36:
        s = r.choice([r"\b", r"^\b", r"\<", r"\b\b"]) + s
    if end < 0.15:
        s += r.choice(LITERALS[:20]) + r"\b"
    elif end < 0.35:
        s += "$"
    elif end < 0.36:
        s += r.choice([r"\b", r"\b$", r"\>"])
    return s


def pattern(r):
    p = "|".join(alternative(r) for _ in range(r.choice([1, 1, 1, 1, 2, 3])))
    return p.encode() if p.strip() and not p.lstrip().startswith("#") else b"a"


def grep(pattern, text, locale):
    """The exit code and the numbers of the lines, or None when a back-reference keeps grep busy."""
    try:
        p = subprocess.run(["/usr/bin/grep", "-aniE", "-e", pattern], input=text, capture_output=True, env={"LC_ALL": locale}, timeout=5)
    except subprocess.TimeoutExpired:
        return None
    return p.returncode, {int(line.split(b":")[0]) for line in p.stdout.split(b"\n") if line}


def both_readings(pattern, text, locale):
    """What grep finds in the lines as they are, and what it finds without their NUL bytes."""
    found = [grep(pattern, t, locale) for t in (text, text.replace(b"\0", b""))]
    return None if None in found else (max(code for code, _ in found), found[0][1] | found[1][1])


def case(seed):
    r = random.Random(seed)
    lines = [b"".join(r.choice(TOKENS) for _ in range(r.randint(0, 6))) for _ in range(90)] + [r.choice(TOKENS) for _ in range(15)] + [b""]
    text = b"\n".join(lines) + b"\n"
    patterns = [pattern(r) for _ in range(12)]
    with tempfile.TemporaryDirectory(dir=WORK) as d:
        for name, data in (("p", b"\n".join(patterns) + b"\n"), ("t", text)):
            with open(f"{d}/{name}", "wb") as f:
                f.write(data)
        rows = subprocess.run([MATCHER, d + "/p", d + "/t"], capture_output=True, check=True).stdout.decode().splitlines()
    assert len(rows) == len(patterns), seed
    results = []
    for p, row in zip(patterns, rows):
        _, kind, rest = row.split(" ", 2)
        mine = {int(n) for n in rest.split(",") if n} if kind == "M" else set()
        for locale in LOCALES:
            found = both_readings(p, text, locale)
            if found is None:
                results.append(("grep ran too long",))
            elif kind == "R":
                results.append(("both refuse",) if found[0] > 1 else ("only the program refuses",))
            elif found[0] > 1:
                results.append(("RED accepts what grep refuses", seed, locale, p))
            elif found[1] - mine:
                results.append(("RED misses a line that grep finds", seed, locale, p, [lines[n - 1] for n in sorted(found[1] - mine)[:4]]))
            else:
                anchor = b"(^" in p or b"|^" in p or b"$)" in p or b"$|" in p
                results.append(((("same lines" if found[1] == mine else "finds more") + (", anchor at an alternative" if anchor else "") + (", hits" if found[1] else "")),))
    return results


def require_locales():
    """Without its locale, grep falls back to C and the comparison proves nothing for that locale."""
    installed = subprocess.run(["locale", "-a"], capture_output=True, text=True, check=True).stdout.lower().replace("-", "").split()
    missing = [name for name in LOCALES if name.lower().replace("-", "") not in installed]
    if missing:
        sys.exit(f"REFUSED: the locales {missing} are not installed")


if __name__ == "__main__":
    require_locales()
    first, count = int(sys.argv[1]), int(sys.argv[2])
    os.makedirs(WORK, exist_ok=True)
    counts, red = collections.Counter(), []
    with ProcessPoolExecutor(12) as pool:
        for results in pool.map(case, range(first, first + count), chunksize=4):
            for result in results:
                counts[result[0]] += 1
                if result[0].startswith("RED"):
                    red.append(result)
    for name, n in counts.most_common():
        print(f"{n:8d}  {name}")
    for result in red[:20]:
        print("  ", *result)
    print(f"{'RED' if red else 'GREEN'} fuzz, seeds {first} to {first + count - 1}, {sum(counts.values())} comparisons")
    sys.exit(bool(red))

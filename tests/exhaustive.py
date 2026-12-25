#!/usr/bin/env python3
"""tests/run.sh python3 tests/exhaustive.py: every character against patterns of each kind, compared with GNU grep.

The text has every code point alone, before and after "ab", between two "ab", two "ž" and two "-"; every single byte in the
same way; and every line of two ASCII characters. The program must find every line that grep finds in each of three locales.
Build first: cargo build --release --example matching_lines
"""
import cap  # noqa: F401

import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

from fuzz import LOCALES, MATCHER, WORK, require_locales

PATTERNS = r"""^.$
^[^a]$
^[^h]$
^[^c]$
^[^ch]$
^[^0-9]$
^[^a-z]$
^[^[:space:]]$
^[^[:alnum:]]$
^[^[:upper:]]$
^\w$
^\W$
^\s$
^\S$
^[[:alpha:]]$
^[[:lower:]]$
^[[:punct:]]$
^[[:space:]]$
^[[:cntrl:]]$
^[[:print:]]$
^[[:digit:]]$
^[a-z]$
^[A-Z]$
^[0-9]$
^[c-h]$
^[ch]$
^[k]$
^[s]$
^k$
^i$
^ž$
^x?[^0]$
^..$
^[^a]{2}$
\bab
ab\b
\bab\b
\bž
ž\b
\bk
i\b
\bk\b
^ab.ab$
ab[^k]ab
ab\Sab
ab\wab
ab\Wab
^-[[:alpha:]]-$
ab[a-z]ab
(^|[^a-z])ab
ab([^a-z]|$)
(^|b)[^0-9]($|a)
(^ab|-$)
^(k|[^a-z])$
\bk|h\b
^.{1,2}$""".split("\n")


def main():
    require_locales()
    os.makedirs(WORK, exist_ok=True)
    text, patterns = WORK + "/exhaustive.txt", WORK + "/exhaustive.patterns"
    chars = [chr(c) for c in range(1, 0x110000) if c != 10 and not 0xD800 <= c <= 0xDFFF]
    singles = [bytes([b]) for b in range(1, 256) if b != 10]
    with open(text, "wb") as f:
        for around in ("|", "|ab", "ab|", "ab|ab", "ž|ž", "-|-"):
            before, after = around.split("|")
            f.write("".join(before + c + after + "\n" for c in chars).encode())
        f.write(b"".join(before + b + after + b"\n" for b in singles for before in (b"", b"ab") for after in (b"", b"ab")))
        f.write(b"".join(a + b + b"\n" for a in singles[:126] for b in singles[:126]))
    with open(patterns, "w") as f:
        f.write("\n".join(PATTERNS) + "\n")
    with open(text, "rb") as f:
        total = sum(1 for _ in f)

    def flags(numbers):
        """One byte per line, because sets of a million numbers for each pattern do not fit into the memory limit."""
        found = bytearray(total + 1)
        for n in numbers:
            found[n] = 1
        return found

    mine = {}
    for row in subprocess.run([MATCHER, patterns, text], capture_output=True, check=True).stdout.decode().splitlines():
        n, kind, rest = row.split(" ", 2)
        assert kind == "M", (PATTERNS[int(n) - 1], rest)
        mine[int(n) - 1] = flags(int(x) for x in rest.split(",") if x)

    def compare(job):
        i, locale = job
        p = subprocess.run(["/usr/bin/grep", "-aniE", "-e", PATTERNS[i], text], capture_output=True, env={"LC_ALL": locale})
        assert p.returncode < 2, (PATTERNS[i], p.stderr)
        grep = flags(int(line.split(b":", 1)[0]) for line in p.stdout.split(b"\n") if line)
        return i, locale, [n for n in range(total + 1) if grep[n] and not mine[i][n]], sum(grep), sum(mine[i])

    red = 0
    with ThreadPoolExecutor(4) as pool:
        for i, locale, missed, in_grep, in_mine in pool.map(compare, [(i, locale) for i in range(len(PATTERNS)) for locale in LOCALES]):
            red += bool(missed)
            print(f"{'RED misses ' + str(missed[:6]) if missed else 'ok'} {locale:12s} {PATTERNS[i]}: grep {in_grep}, program {in_mine}")
    print(f"{'RED' if red else 'GREEN'} exhaustive, {total} lines, {len(PATTERNS)} patterns in {len(LOCALES)} locales")
    sys.exit(bool(red))


main()

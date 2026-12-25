"""Scratch repositories and checks for the test scripts. HOOK=<file> selects another program than the release build."""
import cap  # noqa: F401

import os
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HOOK = os.path.abspath(os.environ.get("HOOK", ROOT + "/target/release/forbidden-patterns-git-hook"))
REFUSED = b"pre-commit: checking the staged changes failed, refusing the commit.\n"
GROUP = b'(group "all")'
GIT_FAILED = b"pre-commit: reading the staged diff failed, see the errors above. A diff or textconv driver from the git config can be the cause.\n"


def scratch(name):
    os.makedirs(ROOT + "/tests/work", exist_ok=True)
    return tempfile.mkdtemp(prefix=name + "-", dir=ROOT + "/tests/work")


def toml(patterns):
    """A patterns file with one group, from patterns that are separated by newlines."""
    return "[groups.all]\npatterns = [\n" + "".join(f"  '{p}',\n" for p in patterns.split("\n") if p) + "]\n"


def raw(x):
    return x if isinstance(x, bytes) else str(x).encode()


def lines(*texts):
    return b"".join(raw(t) + b"\n" for t in texts)


def environment(extra=None):
    """Nothing of the git around the test gets in: neither its config nor the variables that git sets for a hook."""
    env = {k: os.environ[k] for k in ("HOME", "USER", "LOGNAME") if k in os.environ}
    env.update(PATH="/usr/bin:/bin", LC_ALL="C.UTF-8", GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    for who in ("AUTHOR", "COMMITTER"):
        env.update({f"GIT_{who}_NAME": "T", f"GIT_{who}_EMAIL": "t@example.com"})
    # git clones a submodule from a local path only with this, and `git submodule` does not read it from the repository.
    env.update(GIT_CONFIG_COUNT="1", GIT_CONFIG_KEY_0="protocol.file.allow", GIT_CONFIG_VALUE_0="always")
    env.update(extra or {})
    return env


class Repo:
    def __init__(self, path, patterns):
        self.path, self.patterns = path, path + ".toml"
        self.git("init", "-q", "-b", "main", path, cwd="/")
        self.set_patterns(patterns)
        self.git("config", "hooks.forbiddenPatternsFile", self.patterns)

    def set_patterns(self, patterns):
        """Bytes are the whole file, text is one pattern per line."""
        with open(self.patterns, "wb") as f:
            f.write(patterns if isinstance(patterns, bytes) else toml(patterns).encode())

    def git(self, *args, cwd=None, check=True, extra=None):
        p = subprocess.run(["git", *args], cwd=cwd or self.path, env=environment(extra), capture_output=True)
        if check and p.returncode:
            raise RuntimeError(f"git {args}: {p.stderr}")
        return p

    def write(self, files):
        for name, data in files.items():
            file = os.path.join(os.fsencode(self.path), raw(name))
            if data is None:
                os.unlink(file)
                continue
            os.makedirs(os.path.dirname(file), exist_ok=True)
            with open(file, "wb") as f:
                f.write(data)

    def stage(self, files):
        self.write(files)
        self.git("add", "-A", "-f", ".")

    def commit(self, files=None, message="base"):
        """A commit that no hook sees, for building the history."""
        if files is not None:
            self.stage(files)
        self.git("-c", "core.hooksPath=/dev/null", "commit", "-q", "--allow-empty", "-m", message)

    def head(self):
        return self.git("rev-parse", "-q", "--verify", "HEAD", check=False).stdout

    def run(self, *args, cwd=None, extra=None):
        p = subprocess.run([HOOK, *(args or ["pre-commit"])], cwd=cwd or self.path, env=environment(extra), capture_output=True)
        return p.returncode, p.stdout, p.stderr


def blocked(hits=(), paths=()):
    """The exit code, stdout and stderr for the hits (file, line, text) and the new paths that match."""
    err = b"".join(b"pre-commit: forbidden identifier " + GROUP + b" in " + raw(f) + b":" + raw(n) + b": " + raw(t) + b"\n" for f, n, t in hits)
    if hits:
        err += b"pre-commit: %d staged line(s) match a forbidden pattern. Remove them, or amend the pattern file if the match is wrong.\n" % len(hits)
    err += b"".join(b"pre-commit: forbidden identifier " + GROUP + b" in the path " + raw(p) + b"\n" for p in paths)
    if paths:
        err += b"pre-commit: %d new path(s) match a forbidden pattern. Rename them.\n" % len(paths)
        err += b"pre-commit: only a person may decide that the name of a directory can be published, never a coding agent. "
        err += b"That person runs once: FORBIDDEN_PATTERNS_ALLOW_DIR=<directory> git commit\n"
    return (1 if err else 0), b"", err


class Checks:
    def __init__(self, name):
        self.name, self.work, self.count, self.failed = name, scratch(name), 0, 0

    def ok(self, name, condition, info=""):
        self.count += 1
        if not condition:
            self.failed += 1
            print(f"FAIL {name}: {info!r:.900}")

    def eq(self, name, got, want):
        self.ok(name, got == want, (got, "expected", want))

    def finish(self):
        print(f"{'RED' if self.failed or not self.count else 'GREEN'} {self.name}: {self.count} checks, {self.failed} failed")
        if not self.failed:
            shutil.rmtree(self.work)
        sys.exit(bool(self.failed) or not self.count)

"""Stops the test unless this process has a memory limit of 4 GB or less. Every test script imports it first."""
import os
import sys


def memory_cap():
    """The smallest memory.max from the cgroup of this process up to its scope, None when there is none."""
    caps = []
    path = open("/proc/self/cgroup").read().strip().split("::", 1)[1]
    while path not in ("", "/"):
        try:
            value = open(f"/sys/fs/cgroup{path}/memory.max").read().strip()
        except OSError:
            value = "max"
        if value != "max":
            caps.append(int(value))
        if path.endswith(".scope"):
            break
        path = os.path.dirname(path)
    return min(caps, default=None)


if (memory_cap() or 1 << 62) > 4 << 30:
    sys.exit("REFUSED: no memory limit of 4 GB or less on this process. Run it through tests/run.sh")

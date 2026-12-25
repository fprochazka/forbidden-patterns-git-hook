"""Builds the program and runs every test script. Started by tests/run.sh."""
import cap  # noqa: F401

import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
BUILD = ["cargo", "build", "--release", "--quiet", "--locked", "--jobs", "4"]
SCRIPTS = ["test_pre_commit.py", "test_failures.py", "test_commits.py", "test_config_hooks.py", "test_groups.py"] + [f"test_random.py {i * 200} 200" for i in range(4)]


def run(script):
    return subprocess.run([sys.executable, *script.split()], cwd=HERE, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)


for command in (BUILD, BUILD + ["--features", "panic-for-tests", "--target-dir", "target/panic"]):
    subprocess.run(command, cwd=os.path.dirname(HERE), check=True)
with ThreadPoolExecutor(4) as pool:
    results = list(pool.map(run, SCRIPTS))
for p in results:
    sys.stdout.write(p.stdout.decode(errors="replace"))
red = any(p.returncode for p in results)
print("RED" if red else "GREEN", "all tests")
sys.exit(red)

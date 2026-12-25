#!/usr/bin/env bash
# tests/run.sh [command...]: runs the command, or without one all Python tests, in one systemd scope with 4 GB of memory, no
# swap, 400 processes and 5 minutes, or CAP_SECONDS. A broken test then ends itself and not the computer. The tests refuse to run without it.
#
# In a system without a user session, such as a CI runner, CAP_SCOPE="sudo systemd-run --uid=$(id -u)" starts the scope.
set -euo pipefail
cd "$(dirname "$0")/.."

if [ "${1:-}" = --in-scope ]; then
  shift
  code=0
  "$@" || code=$?
  scope=/sys/fs/cgroup$(cut -d: -f3 /proc/self/cgroup)
  kills=$(awk '$1 == "oom_kill" { print $2 }' "$scope/memory.events")
  forks=$(awk '$1 == "max" { print $2 }' "$scope/pids.events")
  echo "scope: exit $code, peak $(($(<"$scope/memory.peak") / 1048576)) MB with page cache, $SECONDS s"
  if [ "$kills" != 0 ] || [ "$forks" != 0 ]; then echo "RED: the memory or process limit was reached"; exit 99; fi
  exit "$code"
fi

[ $# -gt 0 ] || set -- python3 tests/all.py
# shellcheck disable=SC2086 # the scope command is a list of words
exec ${CAP_SCOPE:-systemd-run --user} --scope -q -p MemoryMax=4G -p MemorySwapMax=0 -p TasksMax=400 -p RuntimeMaxSec="${CAP_SECONDS:-300}" -- bash tests/run.sh --in-scope "$@"

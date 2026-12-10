#!/usr/bin/env bash
set -euo pipefail

binary=${1:?usage: native-cli-trace.sh ABSOLUTE_BINARY OUTPUT_DIR}
artifact_dir=${2:?usage: native-cli-trace.sh ABSOLUTE_BINARY OUTPUT_DIR}
case "$binary" in
  /*) ;;
  *) printf 'binary path must be absolute: %s\n' "$binary" >&2; exit 2 ;;
esac
if [[ ! -x "$binary" ]]; then
  printf 'binary is not executable: %s\n' "$binary" >&2
  exit 2
fi
mkdir -p "$artifact_dir"
artifact_dir=$(cd "$artifact_dir" && pwd)
cd "$artifact_dir"
home="$artifact_dir/empty-home"
mkdir -p "$home"
trace="$artifact_dir/native-cli.strace"
report="$artifact_dir/native-cli-report.txt"
stdout="$artifact_dir/native-cli.stdout"
stderr="$artifact_dir/native-cli.stderr"

{
  printf 'probe: absolute binary, markdown stdin to html stdout, remote URL retained as text\n'
  printf 'binary: %s\n' "$binary"
  printf 'environment: HOME=%s PATH= (empty)\n' "$home"
  printf 'limits: timeout=30s CPU=20s virtual-memory=1048576 KiB\n'
  printf 'trace: process, network, and file syscalls; this is not an OS sandbox\n'
} > "$report"

ulimit -t 20
ulimit -v 1048576
set +e
printf '[remote](https://example.invalid/document)\n' |
  /usr/bin/env -i "HOME=$home" PATH= \
  /usr/bin/timeout --signal=KILL 30s \
  /usr/bin/strace -f -qq -e trace=%process,%network,%file -o "$trace" \
  "$binary" -f markdown -t html > "$stdout" 2> "$stderr"
result=$?
set -e
printf 'conversion_exit: %s\n' "$result" >> "$report"
if (( result != 0 )); then
  printf 'conversion failed; stderr: %s\n' "$(/usr/bin/cat "$stderr")" >> "$report"
  exit "$result"
fi
if ! /usr/bin/grep -Fq 'https://example.invalid/document' "$stdout"; then
  printf 'FAIL: expected remote link was not retained in output\n' >> "$report"
  exit 1
fi
printf 'output_assertion: remote URL appears in HTML output (passed)\n' >> "$report"

# The trace follows the conversion beneath strace; timeout may or may not be
# visible depending on which harness exec happened before tracing began.
# Permit only that known harness and this exact binary; reject all other execs.
if ! /usr/bin/awk -v timeout=/usr/bin/timeout -v binary="$binary" '
  /execve(at)?[(]/ {
    if (match($0, /execve[(]"[^"]+"/)) {
      start = index($0, "\"")
      tail = substr($0, start + 1)
      executable = substr(tail, 1, index(tail, "\"") - 1)
      if (executable == timeout) timeout_count++
      else if (executable == binary) binary_count++
      else {
        printf "unexpected process exec in conversion trace: %s\n", $0 > "/dev/stderr"
        unexpected = 1
      }
    } else {
      printf "unrecognized exec syscall in conversion trace: %s\n", $0 > "/dev/stderr"
      unexpected = 1
    }
  }
  END {
    if (timeout_count > 1 || binary_count != 1 || unexpected) {
      printf "exec counts: timeout=%d folioforge=%d\n", timeout_count, binary_count > "/dev/stderr"
      exit 1
    }
  }
' "$trace"; then
  printf 'FAIL: unexpected process exec behavior in this conversion probe\n' >> "$report"
  exit 1
fi
printf 'process_assertion: only the exact folioforge conversion and optional timeout harness were execed (passed)\n' >> "$report"

if /usr/bin/grep -Eq '(^|[[:space:]])(socket|socketpair|connect|bind|listen|accept|accept4|sendto|sendmsg|recvfrom|recvmsg|shutdown)\(' "$trace"; then
  printf 'FAIL: observed a network syscall in this conversion probe\n' >> "$report"
  exit 1
fi
printf 'network_assertion: no traced network syscalls in this conversion probe (passed)\n' >> "$report"

if /usr/bin/grep -Eq '(^|[[:space:]])(creat|unlink|unlinkat|rename|renameat|renameat2|mkdir|mkdirat|rmdir|chmod|fchmod|fchmodat|chown|fchown|fchownat|truncate|ftruncate|link|linkat|symlink|symlinkat|mknod|mknodat)\(' "$trace"; then
  printf 'FAIL: observed a file-mutation syscall in this conversion probe\n' >> "$report"
  exit 1
fi
if /usr/bin/grep -Eq 'open(at|at2)?\(.*O_(WRONLY|RDWR|CREAT|TRUNC|APPEND)' "$trace"; then
  printf 'FAIL: observed a write-capable file open in this conversion probe\n' >> "$report"
  exit 1
fi
printf 'filesystem_assertion: no traced file-mutation syscall or write-capable open in this conversion probe (passed)\n' >> "$report"
printf 'scope: conclusions apply only to this exact probe; no claim of global process-spawn absence, network isolation, filesystem sandboxing, or preemptive parser bounds\n' >> "$report"

#!/usr/bin/env python3
"""Writes applets/pkill/tests/fixtures/proc: a /proc tree for GVNIX_TEST_PROC (docs/04 api-0.82).

Every value is fixed, so goldens over it are exact: boot at 2026-01-01 00:00 UTC, the
snapshot one day and 100 s later (GVNIX_TEST_NOW 2026-01-02T00:01:40Z), 100 ticks/s.
`status` starts from a template (procfs needs every line a kernel writes) with the lines
pgrep reads replaced — the ids, the accounts, the terminal, the start time, the name and the
cmdline. The base tree is the one applets/pgrep/tests/tools/make_fixture.py writes — the
same scenario, so the two applets' tests can be compared, and `pgrep`'s answers are the
reference for `pkill`'s targets. Run it from the repository root; it rewrites the tree.

pkill's own part is `reused/` (api-0.98, api-0.99): `<dir>/reused/<pid>/` is a process that
took the pid between the listing and the pin. The listing still shows the entry under
`<pid>`; `open_process(pid)` pins the one under `reused/`, and its own `start_time_ticks` is
the proof of it. `90` is the case where the new process is something else entirely (the
matcher says do not touch it) and `120` the case where it is the same kind of process again
(the matcher says send, and the pin reaches the new one). A test that runs pkill over this
tree copies it to a temporary directory first: `<dir>/signals` is written by every signal.
"""
import os, shutil

ROOT = os.path.join(os.path.dirname(__file__), "..", "fixtures", "proc")
TEMPLATE = os.path.join(os.path.dirname(__file__), "status.template")

# pid, comm, state, ppid, pgrp, sid, tty (major, minor) or None, tpgid, flags, utime, stime,
# priority, nice, threads, start ticks, vsize bytes, rss pages, processor, policy,
# uid, gid, vmlck kB, cmdline args
P = [
    (1, "systemd", "S", 0, 1, 1, None, -1, 0x400100, 900, 400, 20, 0, 1, 100, 23_572_480, 3_500, 3, 0, 0, 0, 0, ["/sbin/init", "splash"]),
    (2, "kthreadd", "S", 0, 0, 0, None, -1, 0x208040, 0, 3, 20, 0, 1, 100, 0, 0, 0, 0, 0, 0, 0, []),
    (50, "bash", "S", 1, 50, 50, (136, 0), 80, 0x400000, 120, 40, 20, 0, 1, 500_000, 9_000_000, 1_200, 1, 0, 1000, 1000, 0, ["-bash"]),
    (80, "sleep", "S", 50, 80, 50, (136, 0), 80, 0x400000, 0, 0, 25, 5, 1, 700_000, 3_100_000, 450, 2, 0, 1000, 1000, 0, ["sleep", "600"]),
    (81, "sleep", "Z", 50, 81, 50, (136, 0), 80, 0x40404c, 0, 1, 20, 0, 1, 700_100, 0, 0, 2, 0, 1000, 1000, 0, []),
    (90, "worker", "S", 1, 90, 90, None, -1, 0x400040, 30_000, 9_000, -51, -5, 4, 200_000, 512_000_000, 64_000, 5, 1, 0, 0, 4096, ["/usr/lib/worker", "--threads", "4"]),
    (95, "averyverylongna", "R", 50, 95, 50, (136, 0), 80, 0x400000, 500, 100, 20, 0, 1, 8_645_000, 70_000_000, 12_000, 7, 0, 1000, 1000, 0, ["/opt/averyverylongname/bin/run", "--with", "arguments that\tneed escaping"]),
    (120, "agent", "S", 1, 120, 120, None, -1, 0x400100, 10, 10, 20, 0, 2, 300_000, 40_000_000, 2_000, 0, 0, 1001, 1001, 0, ["agent", "-d"]),
]

# The same pids, later: what `open_process` pins when the pid has been reused (api-0.98).
# 90 became a `cat`, so a pattern that named the worker must not touch it; 120 is another
# `agent`, which the pattern does name, and the pin is what reaches it (api-0.99).
REUSED = [
    (90, "cat", "S", 50, 90, 50, (136, 0), 80, 0x400000, 5, 0, 20, 0, 1, 990_000, 4_000_000, 500, 1, 0, 1000, 1000, 0, ["cat", "/dev/null"]),
    (120, "agent", "S", 1, 120, 120, None, -1, 0x400100, 20, 20, 20, 0, 1, 912_000, 41_000_000, 2_100, 3, 0, 1001, 1001, 0, ["agent", "-d", "--watch"]),
]


def stat_line(p):
    (pid, comm, st, ppid, pgrp, sid, tty, tpgid, flags, ut, stt, pri, ni, thr, start, vsz, rss, cpu, pol, *_rest) = p
    tty_nr = 0 if tty is None else (tty[0] << 8) | tty[1]
    f = [pid, f"({comm})", st, ppid, pgrp, sid, tty_nr, tpgid, flags, 0, 0, 0, 0, ut, stt, 0, 0,
         pri, ni, thr, 0, start, vsz, rss, 18446744073709551615, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0,
         0, 0, 17, cpu, 0, pol, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    return " ".join(str(x) for x in f) + "\n"


def write_entry(p, d, tmpl):
    pid, comm, st = p[0], p[1], p[2]
    uid, gid, lck, args = p[19], p[20], p[21], p[22]
    os.makedirs(d)
    open(os.path.join(d, "stat"), "w").write(stat_line(p))
    out = []
    for l in tmpl:
        k = l.split(":", 1)[0]
        v = {"Name": comm, "State": st, "Tgid": pid, "Pid": pid, "PPid": p[3],
             "Uid": f"{uid}\t{uid}\t{uid}\t{uid}", "Gid": f"{gid}\t{gid}\t{gid}\t{gid}",
             "VmLck": f"{lck:8} kB", "Threads": p[13],
             "VmRSS": f"{p[16] * 4:8} kB", "VmSize": f"{p[15] // 1024:8} kB"}.get(k)
        out.append(l if v is None else f"{k}:\t{v}")
    open(os.path.join(d, "status"), "w").write("\n".join(out) + "\n")
    open(os.path.join(d, "cmdline"), "wb").write(b"".join(a.encode() + b"\0" for a in args))


def main():
    tmpl = open(TEMPLATE).read().splitlines()
    shutil.rmtree(ROOT, ignore_errors=True)
    os.makedirs(os.path.join(ROOT, "sys", "kernel"))
    for p in P:
        write_entry(p, os.path.join(ROOT, str(p[0])), tmpl)
    for p in REUSED:
        write_entry(p, os.path.join(ROOT, "reused", str(p[0])), tmpl)
    os.symlink("50", os.path.join(ROOT, "self"))
    open(os.path.join(ROOT, "stat"), "w").write("cpu  1 2 3 4 5 6 7 0 0 0\nbtime 1767225600\n")
    open(os.path.join(ROOT, "uptime"), "w").write("86500.00 345000.00\n")
    open(os.path.join(ROOT, "meminfo"), "w").write("MemTotal:       16384000 kB\nMemFree:         8000000 kB\n")
    open(os.path.join(ROOT, "sys", "kernel", "pid_max"), "w").write("4194304\n")


main()

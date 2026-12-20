#!/usr/bin/env python3
"""Writes applets/pidof/tests/fixtures/proc: a /proc tree for GVNIX_TEST_PROC (docs/04 api-0.82).

Every value is fixed, so goldens over it are exact: boot at 2026-01-01 00:00 UTC, the
snapshot one day and 100 s later (GVNIX_TEST_NOW 2026-01-02T00:01:40Z), 100 ticks/s.
`status` starts from the same template `applets/ps/tests/tools/make_fixture.py` uses
(procfs needs every line a kernel writes) with the lines pidof reads replaced — the ids, the
accounts, the state, the name.

The first eight processes are that same scenario, unchanged, so the three process applets can
be read against one another. The four more (140-143) are the shapes pidof's own rules turn on
and off, each one measured in the reference container first (docs/applets/pidof.md §7):

  140  a script started by its path: the kernel named it `backup.sh` while its command line
       says `/bin/sh /tmp/backup.sh`, which is what `-x` compares (`statname` against
       `argv1base`, killall5.c:841-850).
  141  a binary deleted while running: its `exe` link still says `/tmp/gone (deleted)`, which
       is how a path operand still finds it (killall5.c:798-812).
  142  a stopped process (`T`), which the default listing includes; only zombies (`Z`, pid 81)
       are skipped without `-z` (killall5.c:594-596).
  143  a `setproctitle` title: the first word is `my worker pool`, with a space in it, so the
       name comes from `/proc/<pid>/stat` (killall5.c:852-859).

`self` is 50, as in the ps fixture, so `-o %PPID` means "omit 50's parent, pid 1" and a golden
can show what it omits. Run it from the repository root; it rewrites the tree.
"""
import os, shutil, sys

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
    (140, "backup.sh", "S", 50, 140, 50, (136, 0), 80, 0x400000, 20, 5, 20, 0, 1, 780_000, 4_000_000, 500, 1, 0, 1000, 1000, 0, ["/bin/sh", "/tmp/backup.sh"]),
    (141, "gone", "S", 50, 141, 50, (136, 0), 80, 0x400000, 0, 0, 20, 0, 1, 790_000, 2_000_000, 300, 4, 0, 1000, 1000, 0, ["/tmp/gone"]),
    (142, "sleep", "T", 50, 142, 50, (136, 0), 80, 0x400000, 0, 0, 20, 0, 1, 800_000, 1_000_000, 200, 6, 0, 1000, 1000, 0, ["sleep", "400"]),
    (143, "worker", "S", 1, 143, 143, None, -1, 0x400040, 5, 5, 20, 0, 1, 810_000, 8_000_000, 900, 2, 0, 1000, 1000, 0, ["my worker pool", "--id=3"]),
]

# pid -> (exe, cwd), the targets of the two links procfs reports for a process. Absolute
# paths, as on a real /proc; the fixture reader only readlinks them, it never opens them.
# 2 (kthreadd) and 81 (the zombie) have none: a kernel thread has no executable and a zombie
# has lost both, so their `exe` is null. 141's target carries the ` (deleted)` suffix the
# kernel adds to the link of a binary that was unlinked while running.
LINKS = {
    1: ("/sbin/init", "/"),
    50: ("/usr/bin/bash", "/home/ubuntu"),
    80: ("/usr/bin/sleep", "/home/ubuntu"),
    90: ("/usr/lib/worker", "/var/lib/worker"),
    95: ("/opt/averyverylongname/bin/run", "/tmp"),
    120: ("/usr/local/bin/agent", "/srv/agent"),
    140: ("/usr/bin/dash", "/home/ubuntu"),
    141: ("/tmp/gone (deleted)", "/tmp"),
    142: ("/usr/bin/sleep", "/home/ubuntu"),
    143: ("/usr/local/bin/worker", "/srv/worker"),
}


def stat_line(p):
    (pid, comm, st, ppid, pgrp, sid, tty, tpgid, flags, ut, stt, pri, ni, thr, start, vsz, rss, cpu, pol, *_rest) = p
    tty_nr = 0 if tty is None else (tty[0] << 8) | tty[1]
    f = [pid, f"({comm})", st, ppid, pgrp, sid, tty_nr, tpgid, flags, 0, 0, 0, 0, ut, stt, 0, 0,
         pri, ni, thr, 0, start, vsz, rss, 18446744073709551615, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0,
         0, 0, 17, cpu, 0, pol, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    return " ".join(str(x) for x in f) + "\n"

def main():
    tmpl = open(TEMPLATE).read().splitlines()
    shutil.rmtree(ROOT, ignore_errors=True)
    os.makedirs(os.path.join(ROOT, "sys", "kernel"))
    for p in P:
        pid, comm, st = p[0], p[1], p[2]
        uid, gid, lck, args = p[19], p[20], p[21], p[22]
        d = os.path.join(ROOT, str(pid))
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
        for name, target in (("exe", LINKS.get(pid, (None, None))[0]),
                             ("cwd", LINKS.get(pid, (None, None))[1])):
            if target is not None:
                os.symlink(target, os.path.join(d, name))
    os.symlink("50", os.path.join(ROOT, "self"))
    open(os.path.join(ROOT, "stat"), "w").write("cpu  1 2 3 4 5 6 7 0 0 0\nbtime 1767225600\n")
    open(os.path.join(ROOT, "uptime"), "w").write("86500.00 345000.00\n")
    open(os.path.join(ROOT, "meminfo"), "w").write("MemTotal:       16384000 kB\nMemFree:         8000000 kB\n")
    open(os.path.join(ROOT, "sys", "kernel", "pid_max"), "w").write("4194304\n")

main()

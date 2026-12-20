#!/usr/bin/env python3
"""Writes applets/ps/tests/fixtures/proct: the threaded fixture tree of 0.1.4 (docs/04
api-0.114), a separate GVNIX_TEST_PROC root for the three ps-threads-* goldens.

One process, pid 7 (`/gvnix sleep __p__ cat`, a gvnix pipeline), with three threads in
`<root>/7/task/<tid>/` named as the core names its stage threads: `gvnix`, `u sleep` and
`u cat` (card §7.8). Every value is fixed, so goldens over it are exact: the same boot
and clock as tests/fixtures/proc (2026-01-01 00:00 UTC, 100 ticks/s). A separate root
leaves the listings of the main fixture (the 0.1.3 goldens) untouched.

`status` starts from a template (procfs needs every line a kernel writes) with the lines
ps reads replaced. Run it from the repository root; it rewrites the tree.
"""
import os, shutil

ROOT = os.path.join(os.path.dirname(__file__), "..", "fixtures", "proct")
TEMPLATE = os.path.join(os.path.dirname(__file__), "status.template")

# pid 7: comm, state, ppid, pgrp, sid, flags, utime, stime, priority, nice, threads,
# start ticks, vsize bytes, rss pages, processor, policy, cmdline
P7 = (7, "gvnix", "S", 1, 7, 7, 0x400000, 10, 5, 20, 0, 3, 200, 20_000_000, 2_500, 2, 0,
      ["/gvnix", "sleep", "__p__", "cat"])

# Its threads: tid, comm, state, utime, stime. The kernel writes a thread's stat with the
# thread group's ppid, pgrp and session and the group's thread count, so a thread row's
# ppid/pgid/sid/NLWP name process 7; its state and CPU time are its own (card §7.8).
T = [
    (7, "gvnix", "S", 10, 5),
    (9, "u sleep", "S", 120, 30),
    (10, "u cat", "R", 0, 0),
]

def stat_line(pid, comm, st, ppid, pgrp, sid, flags, ut, stt, pri, ni, thr, start, vsz,
              rss, cpu, pol):
    f = [pid, f"({comm})", st, ppid, pgrp, sid, 0, -1, flags, 0, 0, 0, 0, ut, stt, 0, 0,
         pri, ni, thr, 0, start, vsz, rss, 18446744073709551615, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0,
         0, 0, 17, cpu, 0, pol, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    return " ".join(str(x) for x in f) + "\n"

def write_proc(d, pid, comm, st, ppid, pgrp, flags, ut, stt, pri, ni, thr, start, vsz,
               rss, cpu, pol, args):
    os.makedirs(d)
    open(os.path.join(d, "stat"), "w").write(
        stat_line(pid, comm, st, ppid, pgrp, pgrp, flags, ut, stt, pri, ni, thr, start,
                  vsz, rss, cpu, pol))
    out = []
    for l in TMPL:
        k = l.split(":", 1)[0]
        v = {"Name": comm, "State": st, "Tgid": pgrp, "Pid": pid, "PPid": ppid,
             "Uid": "0\t0\t0\t0", "Gid": "0\t0\t0\t0",
             "VmLck": "       0 kB", "Threads": thr,
             "VmRSS": f"{rss * 4:8} kB", "VmSize": f"{vsz // 1024:8} kB"}.get(k)
        out.append(l if v is None else f"{k}:\t{v}")
    open(os.path.join(d, "status"), "w").write("\n".join(out) + "\n")
    open(os.path.join(d, "cmdline"), "wb").write(b"".join(a.encode() + b"\0" for a in args))

TMPL = open(TEMPLATE).read().splitlines()

def main():
    shutil.rmtree(ROOT, ignore_errors=True)
    os.makedirs(os.path.join(ROOT, "sys", "kernel"))
    _, comm, st, ppid, pgrp, sid, flags, ut, stt, pri, ni, thr, start, vsz, rss, cpu, pol, args = P7
    write_proc(os.path.join(ROOT, "7"), 7, comm, st, ppid, pgrp, flags, ut, stt, pri,
               ni, thr, start, vsz, rss, cpu, pol, args)
    for tid, comm, st, ut, stt in T:
        # a thread's cmdline is the process's argv (threads share the mm)
        write_proc(os.path.join(ROOT, "7", "task", str(tid)), tid, comm, st,
                   P7[3], P7[4], 0x400000, ut, stt, 20, 0, thr, P7[12], P7[13], P7[14],
                   P7[15], P7[16], args)
    os.symlink("7", os.path.join(ROOT, "self"))
    open(os.path.join(ROOT, "stat"), "w").write("cpu  1 2 3 4 5 6 7 0 0 0\nbtime 1767225600\n")
    open(os.path.join(ROOT, "uptime"), "w").write("86500.00 345000.00\n")
    open(os.path.join(ROOT, "meminfo"), "w").write("MemTotal:       16384000 kB\nMemFree:         8000000 kB\n")
    open(os.path.join(ROOT, "sys", "kernel", "pid_max"), "w").write("4194304\n")

main()
# `vmstat` usage

`gvnix vmstat` is procps-ng 4.0.4's `vmstat` — same options, same order, same bytes of output,
same exit codes, and the same arithmetic down to its quirks (the unrounded `cs` on the first
report, the 4 KiB/page swap scaling, the `Div = 1` guard on an idle interval — all measured
against the reference and listed in [NOTES.md](NOTES.md)). It differs in what a report *is*: the
default report's row is a row of typed fields you can filter, project, route and reformat. The
options every command shares (`--sql`, `--emit`, `--select`, routing, ports, `explain`) are
explained once in [../USAGE.md](../USAGE.md); this page shows them on `vmstat`.

The examples below ran over the test fixture (`applets/vmstat/tests/fixtures/proc`, a small
`/proc` tree read through the `GVNIX_TEST_PROC` test hook): their output is real, the machine is
not. The fixture holds one CPU line (`user 1000 nice 200 system 300 idle 8000 iowait 400 irq 50
softirq 60 steal 70 guest 150 gnice 10`), 54321 context switches, 98765 forks, and the meminfo /
vmstat / diskstats / slabinfo counters the modes read.

## 1. As procps's `vmstat`

```sh
gvnix vmstat                  # one report: the since-boot averages
gvnix vmstat 2 5              # five reports, two seconds apart (the first is the averages)
gvnix vmstat 1 | head -n 5    # forever, until the pipe closes
gvnix vmstat -a               # inact/active instead of buff/cache
gvnix vmstat -w               # wide output (12-wide memory columns)
gvnix vmstat -t               # a timestamp column (and a wider header)
gvnix vmstat -t -w            # both: the header ends in the zone name
gvnix vmstat -n 1 3           # three reports under one header
gvnix vmstat -y               # skip the since-boot report: one report after one delay
gvnix vmstat -f               # forks since boot, and exit
gvnix vmstat -s               # the event-counter block
gvnix vmstat -d               # per-disk statistics
gvnix vmstat -D               # the disk summary
gvnix vmstat -p sda1         # one partition (a leading /dev/ is stripped, as procps strips it)
gvnix vmstat -m               # slabinfo (root-only, as everywhere)
gvnix vmstat -S b             # display unit (b bytes, k/K/m/M; default K = KiB)
gvnix vmstat -h               # procps's own help text, byte for byte
```

```
$ gvnix vmstat
procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------
 r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st gu
 1  1  50000 100000  20000 350000   12   16   100   200   10    5 10  4 79  4  1  2
$ gvnix vmstat -a | sed -n 2p
 r  b   swpd   free  inact active   si   so    bi    bo   in   cs us sy id wa st gu
$ gvnix vmstat -f
        98765 forks
$ gvnix vmstat -p sda1
sda1            reads      read sectors      writes  requested writes
                   10               400          20              2000
$ gvnix vmstat -t -w | head -c 200
--procs-- -----------------------memory---------------------- ---swap-- -----io---- -system-- ----------cpu---------- -----timestamp-----
```

`-V` prints the core's version text — the procps-ng version this port was tested against, in
procps's shape, exactly as every applet prints it; `--help` is procps's text exactly.

## 2. The report row

The default report (`vmstat [delay [count]]`, with `-a`, `-w`, `-t`, `-n`, `-y`, `-S`) emits one
row per report. The schema is the 18 columns of the report, in order: `r b swpd free buff cache
si so bi bo in cs us sy id wa st gu` (`-a` swaps `buff cache` for `inact active`; `-S` scales
the memory columns and `si`/`so` at render time, not in the row). The snapshot/diff options the
core gives every row-producing applet work as usual:

```
$ gvnix vmstat --emit jsonl
{"r":1,"b":1,"swpd":50000,"free":100000,"buff":20000,"cache":350000,"si":12,"so":16,"bi":100,"bo":200,"in":10,"cs":5,"us":10,"sy":4,"id":79,"wa":4,"st":1,"gu":2}
$ gvnix vmstat --sql "WHERE us >= 11"     # no row survives: no output at all
$ gvnix vmstat --sql "WHERE us >= 10" | cat
procs -----------memory---------- ---swap-- -----io---- -system-- -------cpu-------
 r  b   swpd   free   buff  cache   si   so    bi    bo   in   cs us sy id wa st gu
 1  1  50000 100000  20000 350000   12   16   100   200   10    5 10  4 79  4  1  2
```

(`r` is `procs_running − 1`: procps excludes itself from the running count, as everywhere.)

## 3. What stays text-only in 0.1

`-s`, `-d`, `-D`, `-p`, `-m` and `-f` print procps's blocks and exit; they emit no rows and
therefore answer no `--sql`/`--emit` (card §3: the schema is the default report). They are
byte-compared with the reference instead — the recorded GNU rows in
`tests/golden/errors.yaml`, the fixture goldens, and `cargo xtask procdiff vmstat`.

## 4. Things worth knowing

- **The header repeats every `rows − 3` lines.** procps computes the period from the terminal
  (`winhi() - 3`); gvnix reads the same measurement through the core's terminal size, so a
  terminal, a pipe and a file all repeat exactly where the reference does — 21 lines on a pipe
  (NOTES.md quirk 12). `-n` is the only way to stop the repeats.
- **`-y` sleeps one delay.** It skips the since-boot report and runs the loop once more
  (procps's `else num_updates++`) over the baseline snapshot procps takes before the loop, so
  `vmstat -y` takes at least one `delay` seconds and reports a real delta, as the reference does.
- **`-S` takes `k K m M b B` only**: `b`/`B` are bytes, `k` is 10³, `K` is 2¹⁰ (the default),
  `m` is 10⁶, `M` is 2²⁰ (vmstat.c:55-59); anything else is
  `vmstat: -S requires k, K, m or M (default is KiB)`, exit 1, no usage
  (measured; NOTES.md quirk 8).
- **A leading `-1` is an invalid option, not a negative delay** (the option string has no `0` or
  `1`); a negative *count* is only reachable after `--` (`vmstat 1 -- -1`) and wraps to
  `unsigned long`, as C does (NOTES.md quirk 5).
- **`-f` exits wherever it sits**: `vmstat -f -S x` prints the forks and exits 0, because `-f`
  is handled inside the option loop; `vmstat -S x -f` fails on the unit first
  (NOTES.md quirk 7).
- **The first report is the since-boot averages**, with procps's own rounding left out where it
  left it out: `cs` there is divided by the CPU sum unrounded, and an interval with no CPU
  movement prints `id = 100` (NOTES.md quirks 1 and 3).
- **A delay-only run is infinite, as procps's is**, and a count is honoured as given;
  `vmstat 1` ends only on EPIPE or a signal. Only the test-capped runs (docs/05 §G9, fuzz)
  bound the loop, at 100 reports (NOTES.md, deliberate deviations 1).
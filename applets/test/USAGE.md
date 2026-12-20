# `test` usage

`gvnix test` evaluates a POSIX `test` expression exactly as GNU `test` 9.4 does: same
grammar, same messages, same exit codes (0 true, 1 false, 2 syntax error). It prints
nothing but the exit status — everything a script needs is `rc`. The options shared by
every command are in [../USAGE.md](../USAGE.md).

Every example below was run against the binary.

## 1. As GNU `test`

```sh
$ gvnix test; echo rc=$?          # no expression is false
rc=1
$ gvnix test -n; echo rc=$?       # a non-empty operand is true
rc=0
$ gvnix test ''; echo rc=$?       # an empty literal is false
rc=1
$ gvnix test 1 -eq 1; echo rc=$?  # integers: -eq -ne -lt -le -gt -ge
rc=0
$ gvnix test 5 -lt 10; echo rc=$?   # -lt: 5 is less than 10
rc=0
$ gvnix test -l abc -eq 3; echo rc=$?   # -l STRING is its length, an integer operand
rc=0
```

Integers are big integers compared by magnitude (a 20-digit value works; a value that
is not an integer is a syntax error):

```sh
$ gvnix test 99999999999999999999 -eq 99999999999999999999; echo rc=$?   # 20 digits compare by magnitude
rc=0
$ gvnix test 99999999999999999999 -eq x; echo rc=$?   # a non-integer: syntax error, rc=2
test: invalid integer ‘x’
rc=2
```

## 2. Files

The file tests (`-e -f -d -c -b -p -L -S -s -r -w -x -u -g -k -O -G -N`) and the
comparisons (`FILE1 -nt FILE2`, `-ot`, `-ef`) go through the core's file system, so the
policy decides before the file system is asked:

```sh
$ mkdir -p dir && touch empty file && ln -sf file link
$ gvnix test -f file; echo rc=$?   # -f: an existing regular file
rc=0
$ gvnix test -d dir; echo rc=$?   # -d: a directory
rc=0
$ gvnix test -L link; echo rc=$?    # the link itself, not its target
rc=0
$ gvnix test -s empty; echo rc=$?   # `-s`: exists and has a size > 0
rc=1
$ gvnix test file -ef link; echo rc=$?   # same file through two names
rc=0
$ gvnix test -f no-such-file; echo rc=$? # a missing path is the false answer, not an error
rc=1
```

Under a policy that refuses the `test.read` action, the core stops the run: exit 126
with the refusal on stderr (GNU has no such thing — it just answers):

```sh
$ GVNIX_TEST_POLICY=deny gvnix test -f file; echo rc=$?   # a denying policy: refused, rc=126
test: permission denied by policy: test.read on file
rc=126
```

## 3. Combination and precedence

`!` binds tighter than `-a`, `-a` tighter than `-o`; parentheses group:

```sh
$ gvnix test 1 -o 0 -a 0; echo rc=$?      # GNU: 1 -o (0 -a 0) — true; if -o bound tighter, (1 -o 0) -a 0 is false
rc=0
$ gvnix test 1 -a 0 -o 1; echo rc=$?      # GNU: (1 -a 0) -o 1 — true (the line above is the one that pins -a over -o)
rc=0
$ gvnix test 1 -o 0 -a 1; echo rc=$?      # GNU: 1 -o (0 -a 1) — true
rc=0
$ gvnix test '(' 1 -eq 1 ')'; echo rc=$?   # parentheses group
rc=0
$ gvnix test ! 1 -eq 2; echo rc=$?   # ! negates the expression after it
rc=0
```

## 4. Syntax errors

A malformed expression is one line on stderr and exit 2 — never a crash, never exit 1:

```sh
$ gvnix test a b; echo rc=$?              # two words: the operator between is missing
test: missing argument after ‘b’
rc=2
$ gvnix test a -qq b; echo rc=$?   # an unknown operator: binary operator expected
test: ‘-qq’: binary operator expected
rc=2
$ gvnix test 1 -a; echo rc=$?             # an operator with nothing after it
test: missing argument after ‘-a’
rc=2
```

GNU 9.4 has no `<` or `>` operator (their characters are ordinary operands):

```sh
$ gvnix test a '<' b; echo rc=$?   # '<' is not an operator, as in GNU
test: ‘<’: binary operator expected
rc=2
$ gvnix test '<'; echo rc=$?              # alone, `<` is a true literal
rc=0
```

## 5. gvnix differences (NOTES.md)

- A lone `--help`/`--version` prints nothing and exits 0, exactly as GNU does (POSIX
  silence; G11 is waived for `test` — NOTES.md). The option text lives on for the
  unregistered `[` applet.
- An expression nested more than 256 levels of `(` deep answers
  `test: expression nested more than 256 levels deep`, exit 2 — gvnix's cap stands in
  for the stack overflow a recursive parse would give (GNU stays clean far deeper and
  dies of its own overflow past roughly 100,000; NOTES.md).
- `-t FD`: fd 1 and fd 0 answer from the run's own standard output / standard input;
  fd 2 — and every other descriptor — always answers false (the core exposes no hook
  for their tty state; NOTES.md).
- The `[` name is not registered as an applet in this version; the `[ … ]` logic is
  implemented and unit-tested (`src/args.rs`) and comes with the `[` applet.

## 6. Fields and schema

`test` has the text schema `gvnix.text@1` (`gvnix help test --schema`) but emits no
rows — its whole output is the exit status (card §4.1: no fields ever). `--emit` and
`--sql` accept anything and never widen the mask (no pushdown, card §4.3).

```sh
$ gvnix test 1 -eq 1 --gvnix --emit jsonl; echo rc=$?   # --emit jsonl: still only the status
rc=0
```

`test` is a verbatim applet: gvnix options come only after the `--gvnix` marker, so an
`--emit` before it is an operand of the expression, as GNU would see it.

## 7. Waiting with `retry`

`test`'s exit status is exactly the check `retry` waits on, so a script's "is it there yet" becomes one line:

```sh
gvnix retry --tries 10 --min-sleep 500ms -- test -e ready.flag   # wait up to 10 tries for a file
gvnix retry --every 30s --emit jsonl -- test -f done.flag   # a row per check, changed when it flips
```

Each row is one attempt (`gvnix.retry@1`: `attempt`, `status`, `ok`, `state`, `changed`);
`applets/retry/USAGE.md` shows the options in full.
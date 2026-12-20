# `dircolors` usage

`gvnix dircolors` prints the shell commands that set `LS_COLORS`, exactly as GNU `dircolors`
9.4 does, and gives the entries it accumulated as rows with three fields, `line`, `key` and
`value`. The options every command shares (`--sql`, `--select`, `--emit`, routing, ports,
`--explain`) are explained once in [../USAGE.md](../USAGE.md); this page shows them on
`dircolors`.

The examples run with a session environment of `SHELL=/bin/bash` and
`TERM=xterm-256color` — the entries that come out depend on `TERM`, so pin it when you
reproduce them:

```sh
env -i SHELL=/bin/bash TERM=xterm-256color …
```

## 1. As GNU `dircolors`

```sh
$ gvnix dircolors -b                    # Bourne syntax: the built-in database, matched to $TERM
LS_COLORS='rs=0:di=01;34:ln=01;36:…:*.ucf-old=00;90:';   # only the sections that match $TERM apply
export LS_COLORS
$ gvnix dircolors -c                    # C shell syntax: the same entries, different wrapper
setenv LS_COLORS 'rs=0:di=01;34:ln=01;36:…'
$ gvnix dircolors                       # no syntax flag: the shell comes from $SHELL
LS_COLORS='rs=0:…'                      # (/bin/bash → Bourne, csh/tcsh → C shell)
$ gvnix dircolors                       # with $SHELL unset: no answer, exit 1
dircolors: no SHELL environment variable, and no shell type option given

$ printf 'DIR 01;34\nTERM xterm*\n.c 01;32\n' > cfg
$ cat cfg | gvnix dircolors -b -        # a config from stdin; entries after the TERM line count
LS_COLORS='di=01;34:*.c=01;32:';
export LS_COLORS
$ gvnix dircolors -b cfg                # … or from a file operand; `-` is stdin
LS_COLORS='di=01;34:*.c=01;32:';
export LS_COLORS

$ cat cfg | gvnix dircolors --print-ls-colors -   # the display form: one line per entry
^[64;33mtw^I64;33^[0m                     # ESC[<value>m<key><TAB><value>ESC[0m
$ gvnix dircolors -p | head -n 3        # GNU's built-in database, verbatim
# Configuration file for dircolors, a utility to help you set the
# LS_COLORS environment variable used by GNU ls with the --color option.
# Copyright (C) 1996-2023 Free Software Foundation, Inc.

$ gvnix dircolors -p cfg                # `-p` with an operand is an argument error
dircolors: extra operand ‘cfg’
file operands cannot be combined with --print-database (-p)
Try 'dircolors --help' for more information.
```

The exit codes say which thing failed: **1** is a config or environment problem (a missing
`$SHELL`, a line without its second token, a keyword GNU does not know inside an applying
section — `dircolors: -:2: unrecognized keyword BOGUS`), **1** is also an argument error
(the Try line says which); **0** is success, and success with an empty database still
prints the wrapper (`LS_COLORS='';`). A keyword outside an applying section is *not* an
error and is skipped silently, as in GNU. Long options may be abbreviated the way glibc
abbreviates them; the optstring is `bcp`, so there is no `-h` and no `-V` — `--help` and
`--version` are the only ways to the texts.

## 2. Fields

`gvnix help dircolors --schema` shows them. All three are in every row of every invocation
(spec card §4.1: no argument activates one and no argument leaves one out):

| Field | Type | |
|---|---|---|
| `line` | text or bytes | the entry as `key=value`, before the shell quoting |
| `key` | text or bytes | the entry's key: a keyword (`di`, `ex`) or a pattern (`*.c`) |
| `value` | text or bytes | the entry's value: the colour codes, semicolon-separated |

`--print-database` is the one invocation without rows: it emits GNU's database bytes
verbatim, so `gvnix describe dircolors -p` answers with the text schema's `line` and
`lineno` instead.

```sh
$ printf 'TERM *\nDIR 01;34\n.c 01;32\n' | gvnix dircolors --emit jsonl -b -   # each entry a row: line, key, value
{"line":"di=01;34","key":"di","value":"01;34"}
{"line":"*.c=01;32","key":"*.c","value":"01;32"}
```

The rows come in the order GNU accumulates the entries — global sections first in the
keyword's table order, then each matching `TERM`/`COLORTERM` section in file order. A
config file that is not valid UTF-8 stays bytes end to end (04 §7): the fields are
`StrOrBytes`, and nothing on the way out converts.

## 3. What the stage sees

`dircolors` reads `$TERM`, `$COLORTERM` and (only when no syntax flag was given) `$SHELL`
from the *stage's* environment, never from yours, and reads configs from its file operands
or stdin. With no resources declared and no attributes required, the action
`dircolors.read` names the file operands when there are any, and nothing else about the
run needs permission.
## 4. Route in one pass

The rows route like everywhere else: matching entries go to the port, the rest print.

```sh
printf 'TERM *\nDIR 01;34\n.c 01;32\n' > cfg
cat cfg | gvnix dircolors -b - --out_C="key LIKE '*.c'" --port C=file:c.txt   # the *.c entries to c.txt, the rest print
gvnix help dircolors --schema -b   # the three fields (-b: describing needs no $SHELL)
```

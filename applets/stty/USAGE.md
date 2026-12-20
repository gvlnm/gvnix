# `stty` usage

`gvnix stty` prints and changes terminal line characteristics, exactly as GNU coreutils
9.4's `stty` does: same options, same setting words, same bytes of output, same exit
codes. The one difference is scope — gvnix 0.1 refuses the serial-line settings it does
not implement (§3 of the card) with a clear message, never silently (§2 below). The
options every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained
once in [../USAGE.md](../USAGE.md); this page shows what they mean on a terminal tool.

`stty` prints text, not rows: its output is the text schema `gvnix.text@1`
(`line`, `lineno`), so the query options see what you see and nothing more.

## 1. As GNU `stty`

```sh
gvnix stty                        # the settings changed from their defaults
gvnix stty -a                     # every setting, human-readable (-a: --all)
gvnix stty -g                     # every setting, stty-readable (-g: --save)
gvnix stty -F /dev/ttyS0 -a       # that device instead of stdin (-F: --file=DEVICE)
gvnix stty -echo                  # one mode off; -MODE turns any reversible mode off
gvnix stty icanon opost           # several modes on in one go
gvnix stty erase '^M'             # a control character: the character itself
gvnix stty erase undef            # disable one (also: ^-, the integer form)
gvnix stty min 1 time 0           # min/time are always integers
gvnix stty rows 50 cols 100       # the window size (columns: a synonym of cols)
gvnix stty size                   # print "rows cols"
gvnix stty line 0                 # the line discipline
gvnix stty speed                  # print the baud
gvnix stty sane                   # the combinations: sane, raw, cooked, cbreak, nl, ek
gvnix stty -drain                 # apply without waiting for transmission (drain is on
                                  # by default; drain/-drain never suppress the display)
gvnix stty -g > save.txt          # save, then restore later:
gvnix stty "$(cat save.txt)"      # the saved string is one setting word
gvnix stty --help                 # GNU's own usage text
gvnix stty --version              # the core's version text (api-0.137)
```

Every setting word GNU knows that is in scope for 0.1 behaves as GNU's does, including
the negation (`-echo`), the alias spellings (`crterase` for `erase`, `ctlecho` for
`echoctl`, …), and the checking pass: gvnix validates the whole command line before it
opens the terminal, so `gvnix stty -echo nonsense` changes nothing, as GNU's does.

The displays are GNU's own: `-a` in the human-readable layout wrapped at the terminal's
width (or `$COLUMNS`), `-g` as the recoverable string, and no arguments for the settings
that differ from their defaults.

## 2. What gvnix 0.1 refuses

The serial-line settings of card §3 are refused, exit 1, nothing changed, with gvnix's
own message (GNU accepts all of them):

```
$ gvnix stty 9600
stty: ‘9600’: setting the line speed is not supported in gvnix 0.1
$ gvnix stty ispeed 9600
stty: ‘ispeed’: setting the line speed is not supported in gvnix 0.1
$ gvnix stty evenp
stty: ‘evenp’: this setting is not supported in gvnix 0.1
```

The refused words: a bare baud (`9600`, …), `ispeed N`, `ospeed N`, the parity
combinations (`evenp`, `parity`, `oddp`, and their `-…`), `pass8`, `litout` (and their
`-…`), and the old-terminal combinations `tabs`, `decctlq`, `lcase`, `LCASE`, `crt`,
`dec` (and their `-…`). NOTES.md lists every difference from GNU.

## 3. Text, not rows

`stty` has no custom fields: `gvnix help stty --schema` shows the text schema, and in a
pipeline the next stage sees the displayed lines:

```sh
gvnix stty -a | grep icanon       # the mode lines, as text
gvnix run 'stty -g | head -n 1'   # the saved string
```

Because the output is text, `--sql`/`--select`/`--emit` work on it the way the shared
page describes for any text-producing command — `line` and `lineno` are all there is.

## 4. Look before running

Two actions, exactly as the card's Actions table maps them: `stty.read` (Read, always)
and `stty.set` (Write, only when a setting is given). A display-only run (`-a`, `-g`, no
arguments) asks for the read alone; `gvnix actions stty -echo` shows both. With
`-F DEVICE` both carry the device as their path resource, so a policy can refuse the
device itself:

```text
$ gvnix stty -F /some/serial -echo     # with stty.read denied by policy
stty: permission denied by policy: stty.read
```

(exit 126, the core's denial, as for every applet.)

## 5. Planned

- The §3 refusals: `ispeed`/`ospeed`/bare bauds and the parity/old-terminal combinations,
  when a serial line is in scope (owner: not needed to keep going).
- `cdtrdsr`, the one GNU mode name the core has no flag for (NOTES.md).
- `extproc` through an ioctl channel, if the core ever adds one (api-0.136 has only
  `TIOCGWINSZ`/`TIOCSWINSZ`; today gvnix sets the bit through `tcsetattr`, NOTES.md).
- macOS and Windows terminals: the core's terminal API is Unix-only today.
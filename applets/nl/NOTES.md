# `nl` notes — behaviour decisions and their evidence

Behaviour reference: GNU coreutils 9.4 `nl` in the pinned container (`gvnix-gnu-ref`,
`nl (GNU coreutils) 9.4`, glibc 2.39). Every "the reference does X" below was measured
with `cargo xtask gnu-run nl -- <args>` (the container). The host's `nl` on the machine
this round ran is **8.32**, which is *not* the same in this area: 8.32 refuses `-i 0`,
9.4 takes it (`nl.c:528-530`, `INTMAX_MIN..INTMAX_MAX`), so anything measured against
the host binary is noted as such here; differentials that need 9.4 are run through the
copied-out `target/scratch/g94/` binary or inside the container itself.
Upstream reuse and its six measured defects are in `UPSTREAM.md`.

## What this applet is

`nl` numbers the lines of its stage input or of each FILE operand and writes the result.
There is no data model beyond the text: `describe` is `Described::text_transform()`
(`gvnix.text@1`, `opaque` lowering, no pushdown), and every output byte comes from the
input or from the option values — we never invent one (04 §9). `nl.read` is the only
action, with the operands as its resources (§4.4 of the spec card).

Two things make this applet more than a copy of upstream: the **option loop** (GNU's
messages are per-value, in argv order, and exit 1 — clap cannot produce them), and the
**BRE styles** (upstream compiles Rust regex, which is not POSIX BRE).

## The option loop: replay `nl.c`, do not describe it

`args::command()` builds the options (long-option order taken from GNU's `long_options`,
so that an ambiguous abbreviation lists the candidates in the reference's order):

```
$ nl --n
nl: option '--n' is ambiguous; possibilities: '--no-renumber' '--number-separator'
     '--number-width' '--number-format'
Try 'nl --help' for more information.
```

but the values are handled by `args::parse`, which replays the loop in `src/nl.c`: it
walks `ctx.args` in order (`option_events`) and applies each option as getopt reaches it,
so a later `-b` overrides an earlier one and a rejected value is answered **where the
reference answers it** — in argv order, and in the two ways `nl.c` answers, which are
different in the reference. Four classes come out of the replay:

| rejected by | the reference prints | us |
|---|---|---|
| `getopt` itself (unknown option, missing argument, ambiguous abbreviation) | message + `Try 'nl --help' for more information.` | the core's `OptTable` (and with `GETOPT_CONTINUES` below, *every* one of them, in order) |
| `main`'s own check of a value, which ends the program there (`-w 0`, `-l abc`, `-b p\(`) | one message, nothing about `--help`, the loop is over | `UsageError::fatal(msg, 1)`: that line, exit 1, no `Try` line |
| a style or format name the reference does not know (`-b q`, `-n q`) | message, then the loop reads on, and the `Try` line comes from `usage (EXIT_FAILURE)` after the loop | `UsageError::deferred(msg)`, collected and returned whole with `UsageError::chain` |
| a `--help`/`--version` after deferred messages | those messages, then the help, exit 0 | `ParseFailure::DisplayAfter` (the core: api-0.81) |

`NlArgs` carried an `error: Option<String>` for the second row until api-0.81: the point
was that a `UsageError` would add a `Try 'nl --help'` line the reference does not print
and the wrong status. `UsageError::fatal(message, 1)` says exactly the same thing now
(`<prog>: <message>`, exit 1, no `Try` line), so `parse()` answers it and `run()` no
longer prints anything for option values. The style/format row is the opposite case —
measured, `nl -b q` prints the `Try` line, so it *is* a `UsageError`, and api-0.81 adds
that the loop may print more than one of them before that line.

Option values that begin with `-` are option values, not operands (`nl -v -5`, `nl -s
-x-`), and a repeated option takes its **last** value, both because that is what getopt
does. `-h` is header numbering, and GNU `nl` has no `-V`, so `--help`/`--version` are
long-only here; `nl -V` is `nl: invalid option -- 'V'` in the reference and here.

Usage errors need no status handling of their own: in the pinned container a usage error
exits 1 (`nl -V`, and `cat --nope` for that matter — this build reports usage with
`error (EXIT_FAILURE, …)`, not 2), which is what the core's `UsageError` path does.
What does need the handling above is that a rejected **value** prints no `Try` line.

### In-loop and post-loop checks (api-0.80 `OPTIONS_IN_ORDER`, api-0.81 `GETOPT_CONTINUES`)

glibc reports an option error when its loop *reaches* the option, and `nl.c` checks its
values inside that same loop — `while ((c = getopt_long (…)) != -1)` at nl.c:492 is the
loop, its `switch (c)` is what runs between two errors. Which error comes first is
therefore decided by where the check sits in `src/nl.c` (cited below as `nl.c:…`,
`src-ref/gnu94/coreutils-9.4/`; a `case` label and the call in it are quoted together,
e.g. "`-w` 541, call 542-544"). The applet opts in twice (`src/lib.rs`):

- `const OPTIONS_IN_ORDER: bool = true;` — when the core's option table fails at argument
  *k* (`OptTable::check_at`, `crates/gvnix-applet-api/src/getopt.rs:276`), it calls
  `parse()` on the arguments *before* *k* with `ctx.options_cut` set, and an error the
  applet returns there is what the user sees instead of the getopt error;
- `const GETOPT_CONTINUES: bool = true;` — `nl.c`'s `default:` (nl.c:572-574) only sets
  `ok`, so its loop goes on after glibc's error. The core then finds *every* getopt fault
  with `OptTable::check_all` (`getopt.rs:384`), calls `parse()` with `options_cut` on
  what the loop read before each one and on what it read after the last, and prints its
  own lines between the applet's (`registry.rs:277-336`), counting them: an applet
  answer must therefore repeat its whole chain on every prefix.

`args::parse` splits its checks the same way `nl.c` does — `errors` collects the messages
the loop printed and read on, in order, and `UsageError::chain` returns them as one
error; `deferred`/`fatal` say which kind, and the core's `hint` is the `Try` line that
belongs to nl.c:578-579:

| Where in `nl.c` | What the reference does | What `parse()` returns |
|---|---|---|
| **in the loop, prints and reads on** — `error (0, 0, …); ok = false;`: a style name it does not know: `-h` case 498, `build_type_arg` 499, error 501-503; `-b` case 506, 507, error 509-511; `-f` case 514, 515, error 517-519; a format name it does not know: `-n` case 545, error 553-556 | prints the message, keeps reading; the run fails only at `if (!ok) usage (EXIT_FAILURE)` after the loop (578-579), which prints the one `Try` line | `errors.push(UsageError::deferred(msg))`, and at the end of the walk `UsageError::chain(errors)` — so `nl -b x -n y` gives both messages and one `Try` line, `nl -b x -s` gives the message, the core's getopt line, then `Try` (measured: three lines) |
| **in the loop, ends the program there** — a numeric value: `-v` case 522, call 523-525; `-i` 527, 528-530; `-l` 534, 535-537; `-w` 541, 542-544 — every value through `xdectoimax` → `lib/xdectoint.c:70` `error (err_exit ? err_exit : EXIT_FAILURE, …)` with `err_exit = 0`, then `unreachable ()` (xdectoint.c:72) | one message, exit 1, no `Try` line, and the loop never reaches the next option | `errors.push(UsageError::fatal(msg, 1)); return UsageError::chain(errors)` — the walk stops at once, the earlier deferred messages stay in front of it (`-b x -w 0`: two lines, no `Try` line) |
| **in the loop, ends the program there** — a `pBRE` that does not compile: `build_type_arg` at 245, `re_compile_pattern` 266-267, `error (EXIT_FAILURE, 0, "%s", (errmsg))` at 268, reached from the loop's `-h`/`-b`/`-f` calls at 499/507/515 | one message (glibc's own `regexpr` text), exit 1, no `Try` line, nothing after it is read | `UsageError::fatal(message, 1)`, same chain rule (`-b x -bp[`: the style line, then `Invalid regular expression`) |
| **in the loop, glibc's own** — the `while` at 492, `case_GETOPT_HELP_CHAR` 570, `case_GETOPT_VERSION_CHAR` 571, and `default:` 572-574 (`ok = false`, the loop **continues**) | every bad option in order; a help/version prints from inside the loop and exits 0 | nothing: the core's `OptTable` produces these — with `GETOPT_CONTINUES`, `check_all` reports them all (`-Q -W`, `-pQb x`), and after them `DisplayAfter` prints the messages, the help, exit 0 (`-b x --help`, `-Q --help`) |
| **after the loop** — 578-579 `if (!ok) usage (EXIT_FAILURE)`, and the operand list at 609-613: no FILE is stdin, extra operands are never an error, and `nl` has no conflicting options | the `Try` line, or nothing | nothing to skip with `options_cut`: the core prints the one `Try` line for the chain's last entry, and no operand decision is taken from the cut arguments. A value error *behind* a getopt error is answered by the second `parse()` call, on what the loop read after the last fault (`-Q -b x`, `-Q -w x`) |

The rule the core enforces, and the one `parse()` follows: **return the WHOLE chain
every time**. The core's `seen` counter (`registry.rs:289-302`) drops the messages it
already printed, so a call on a longer prefix must repeat the earlier ones rather than
answer only what is new — unit test `two_print_and_continue_errors_come_back_as_one_chain`
asks for the same chain with `options_cut` true and false.

## Numeric values: `xstrtonum`, with the errno text

`nl.c` reads `-v`/`-i` with `xdectoimax` and `-l`/`-w` with `xstrtoumax`, which means the
accept set is C's `strtol`: leading blanks, one sign, decimal digits, nothing after.
Measured, and implemented in `args::check_number`:

| value | the reference |
|---|---|
| `-w ' 5'`, `-w +5`, `-w 0005` | accepted (that width) |
| `-w 0`, `-w -1`, `-l 0` | `nl: invalid line number field width: ‘0’: Numerical result out of range` (ERANGE) |
| `-w 2147483648` | `…: Value too large for defined data type` (EOVERFLOW) |
| `-l 9223372036854775808`, `-v 99999999999999999999` | the EOVERFLOW wording, for those options |
| `-v -`, `abc`, `5x`, `1e3`, `0x10`, `5 ` | the option's own message, with **no** errno text |

So `-w` is `1..=INT_MAX`, `-l` is `1..=INTMAX_MAX`, `-v`/`-i` are the whole of
`intmax_t`; for the unsigned options a value below the minimum is ERANGE, for the signed
ones it is EOVERFLOW (`num_range` encodes exactly that). The errno *text* comes from
`std::io::Error::from_raw_os_error`, which is the same glibc string the C program prints —
we are not free to word these.

Digits are parsed into an `i128` that saturates, so `-v` followed by ten thousand digits
costs time but no memory beyond the argument (08 §2).

## Styles and POSIX BRE

`-b`, `-h`, `-f` take `a`, `t`, `n`, or `pBRE`. Two decisions:

- **Only the first character of the style is read** — the reference reads `optarg[0]`, so
  `-b azzz` numbers every line and `-b tq` numbers every non-empty one. Upstream matched
  the whole string and reported `invalid style: 'azzz'`.
- **`p` is a POSIX basic regular expression**, compiled by `src/bre.rs`. The syntax is what
   `nl.c` asks for: `RE_SYNTAX_POSIX_BASIC & ~RE_CONTEXT_INVALID_DUP &
   ~RE_NO_EMPTY_RANGES`, in `C.UTF-8`. The rows below are all measured with
   `cargo xtask gnu-run nl -- -bp'<pattern>'`, and each is a unit test in `bre.rs`:

| pattern | the reference does | why |
|---|---|---|
| `a\+`, `a\?b` | `\+`/`\?` are interval operators | RE_SYNTAX_POSIX_BASIC |
| `\+`, `^\+`, `\{2\}` (nothing to repeat) | the characters `+`, `?`, `{2}` | `~RE_CONTEXT_INVALID_DUP`: a repetition with no atom is ordinary text, like the leading `*` |
| `` \`a ``, `a\'` | buffer start / buffer end anchors | GNU's `\`\`` and `\'` |
| `b\<`, `\<b`, `\>a` | word **start** and word **end**, not either half of a boundary — `b\<` matches neither `ab c` nor `b x`, and `\>a` can never match at all | translated to the crate's `\b{start}` / `\b{end}`, which are the same thing |
| `[z-a]` | valid, matches nothing | `~RE_NO_EMPTY_RANGES` |
| `[^z-a]` | every character | the same |
| `[[:alpha:]-z]`, `[a-[:alpha:]]` | `Invalid range end` | a class is not a range endpoint |
| `[[.a.]]`, `[=a=]`, `[[.a.]-z]` | exactly the character `a`, and `a-z` as a range | one character is exact in `C.UTF-8`; `[=a=]` does not match `é` there |
| `[[.ab.]]` | `Invalid collating character` | more than one character is not a character |
| `\{` | the character `{` | context, as above |
| `a\{`, `a\{x` | `Unmatched \{` | with an atom, an unterminated interval is an error |
| `a\{x\}`, `a\{\}`, `a\{,x\}`, `a\{2,1\}` | `Invalid content of \{\}` | |
| `a\{32768\}`, `a\{999999999999999\}` | `Regular expression too big` | `RE_DUP_MAX` is 32767; `a\{32767\}` compiles |
| `\)`, `a\)b` | `Unmatched ) or \)` — a different message from `Unmatched ( or \(` | glibc has both |
| `a\0` | the character `0` | `\0` is not a back-reference |
| `a**`, `\(a*\)*` | allowed, and a body that matches empty does not loop forever | `~RE_CONTEXT_INVALID_DUP` again |

- **Back-references are exact.** `\1` is the text that group matched, not that group's
  pattern: `^\(.)y\1$` numbers `xyx` and not `xyy`, and `^\(a*\)b\1$` numbers `aabaa` and
  not `aaba` (both measured; both are golden cases, `nl-bre-backref-dot` and
  `nl-bre-backref-star`). A group may be referenced only after it has closed and only from
  the alternative it was opened in: `\(a\1\)`, `\(a\(b\)\1\)` and `\(a\)\|\1` are all
  `Invalid back reference` in the reference, and here. `\0` is a character.

**Two engines over one parse tree.** A pattern with no back-reference is translated to the
prelude's `regex` engine, which searches a line in time linear in the line — that is the
path a normal `-bp` takes. A pattern with a back-reference cannot be translated (`regex`
has no back-references, and re-using the group's pattern is only right when the group can
match one text), so `bre.rs` matches it with a backtracking tree walk that binds each
group to the text it actually matched and tries the alternatives on failure. `nl` only asks
whether a line matches, so leftmost-first versus leftmost-longest makes no difference to
either engine; that is what makes the translation legitimate.

**Two bounds**, because a tree walk costs time and memory that the pattern controls (08 §2).
Neither is allowed to change an answer: past either one the search reports that it could not
finish, and `run.rs` prints `nl.c`'s own message for a failed `re_search` —
`nl: error in regular expression search`, exit 1, with everything already written still
written — exactly the shape of the line-number overflow. A wrong number on ordinary input is
worse than a stop:

- a pattern nesting more than 200 `\(` groups is refused at compile time with `Invalid
  regular expression`. Measured context: the reference compiles 1000 nested groups and
  **segfaults** at 20 000; a stack overflow in a Rust applet would abort the process, so the
  limit is ours.
- one line's search is capped at 20 000 000 machine steps over a stack of at most 100 000
  frames. **The matcher keeps its own stack** (`Frame` in `src/bre.rs`), so nothing in it
  recurses per repetition: a starred group over a long line costs heap, not Rust stack, and
  the frame cap bounds memory only (a frame is 56 bytes, with a 40-byte link and a 32-byte
  capture record next to it, so the cap is ~16 MiB). The first review round had a 1000-frame
  recursion limit instead, which a line could reach: `^\(.*\)\1$` over a 2000-character line
  left it unnumbered while the reference numbers it in no time.

What the two numbers are, measured. Cost of one step in the release binary: 181.1 M steps in
0.73 s and 261.5 M in 2.02 s, so ~5 ns, so this budget is ~0.1 s of search for one line.
The reference's own time for the same inputs, from the pinned container (0.46 s of that is
container start-up), against what this matcher costs for them:

| pattern | line | the reference | this matcher |
|---|---|---|---|
| `^\(.*\)\1$` | 2000 chars, doubled | 0.02 s, numbers it | 7 012 steps, 4 003 frames |
| `^\(.*\)\1$` | 6000 chars, doubled | 0.03 s, numbers it | 21 012 steps, 12 003 frames |
| `^\(\(a\)*\)\1$` | 1000 `a`s | 0.00 s, numbers it | 6 513 steps, 2 003 frames |
| `^\(\(a\)*\)\1$` | 3000 `a`s | 0.07 s, numbers it | 19 513 steps, 6 003 frames |
| `^\(a\|b\)*\1$` | 1000 `a`s | 0.72 s, numbers it | 7 010 steps, 4 005 frames |
| `^\(a\|b\)*\1$` | 3000 `a`s | past 10 s (18 s measured by the review) | 21 010 steps, 12 005 frames |
| `^\(.*\)\(.*\)\(.*\)\1\2\3$` | 41 chars | 0.02 s, no | 83 492 steps |
| `^\(.*\)\(.*\)\(.*\)\1\2\3$` | 81 chars | 0.79 s, no | 580 522 steps |
| `^\(.*\)\(.*\)\(.*\)\1\2\3$` | 161 chars | past 10 s | 4.32 M steps, 19 ms |
| `^\(.*\)×4\1\2\3\4$` (4 groups) | 41 chars | 0.21 s, no | 969 510 steps |
| `^\(.*\)×4\1\2\3\4$` (4 groups) | 81 chars | 5.0 s, no | 12.6 M steps |
| `^\(.*\)×8\1…\8$` (8 groups) | 40 chars | **past 120 s** | 22.6 M needed → past the budget, the error above |

So everything the reference finishes in about a second costs this matcher under 600 000 steps,
the 20 M budget is 30 times above that, and the first rows of the table are 3 orders of
magnitude below it. `cargo test -p applet-nl --lib -- --ignored --nocapture
the_costs_behind_the_two_bounds` re-runs the measurement half of that table.

The **deviation** that comes with the bounds, approved in the second review round: where the
reference would keep searching (and for `^\(a\|b\)*\1$` over 3000 `a`s does for 18 s, and for
eight `\(.*\)` groups over 20 characters for more than 120 s), we stop at the budget with
`nl.c`'s own message. `nl-err-regex-search-budget` is that case end to end;
`the_search_bound_is_reached_instead_of_hanging` and `the_frame_bound_is_reached_too` are its
two limits.

## What the third review round fixed

The heap rewrite of round 2 broke back-references. Cause: every shape that takes a step
(`Concat`, `Alt`, `Group`, `Repeat`) first puts *what follows it in the same node list* on
the continuation chain, and then descends. `Repeat` was the one that did not: it pointed its
`Rep` link straight at the frame's own continuation. So the tail of the sequence after a `*`,
`+` or `\{m,n\}` was never matched — `^\(a\)*\1$` finished the star, jumped to "pattern
over", and called `b` a match. `\(a\)*\1` on `b`, `\([ab]\)\1*c`, `\(a\|b\)\{2\}\1`,
`\(x\)\{0\}\1` and the rest of the review's probes came out the same way. Measured before
and after against `nl 9.4`; `\(x\)\{0\}\1` is the same thing from the other side: a group
that takes no part leaves its reference unset, and an unset reference **fails** — it never
matches the empty string.

Why nothing caught it: a dropped tail can only produce a **false positive**, and every
existing assertion through that path (`a**b`, `\(a*\)*b`, `\(a\)*c`, the golden BRE cases)
asserted a line that *does* match. The matrix had no row with something after a quantified
group either. Three guards now:

- `the_two_engines_agree_on_every_pattern_they_can_both_answer`: for a pattern **without** a
  back-reference there are two routes, the `regex` translation and the tree matcher, and they
  must answer the same. The test generates **1024 patterns** (atoms, `.`, brackets, `\w`,
  every quantifier, groups, alternations, anchors, and always something after the quantified
  part) and runs them over **63 lines** — every string over `{a,b}` up to length 5 — so
  **64 512 answers** must agree. It takes no reference, and it fails on the bug above with
  `^\(a\)*$` on `b`.
- `a_reference_to_a_group_that_took_no_part_fails` and
  `a_repetition_continues_with_what_follows_it`: one assertion per probe from the review, and
  the ten-line corpus's expected match sets as the reference produced them.
- `tests/gnu-diff.yaml` gains the three rows `\(a\)*\1`, `\([ab]\)\1*c`,
  `\(a\|b\)\{2\}\1` — three vectors over eight corpora, as stdin and as a FILE operand, so
  48 comparisons more and 1248 in all, all identical. The golden cases
  `nl-bre-backref-unset-group`, `-starred`, `-after-repeat`, `-after-interval` are the same
  probes end to end, recorded from GNU.

## What the fourth review round fixed

Two rules the random-pattern comparison (below) exposed. Both were ours.

**1. Which groups a back-reference may name, around an alternation.** glibc's
`parse_reg_exp` keeps the *union* of the groups completed in the branches once the
alternation has ended; only *inside* a branch is the set reset to what was closed before the
alternation began. So:

| pattern | the reference | before the fix |
|---|---|---|
| `^\(\(a\)\|b\)\2$` on `aa` | numbers it | `Invalid back reference` |
| `^\(\(a\)\|b\)*\2$` on `aa` | numbers it | the same error |
| `\(a\|\(b\)\)\2` on `bb` | numbers it | the same error |
| `\(\(a\)\|b\)\|\2` | `Invalid back reference` | `Invalid back reference` (unchanged) |
| `\(a\)\|\1`, `\(a\)\1\|\1` | `Invalid back reference` | unchanged |

A reference to a group whose branch did not run is **unset**, and an unset reference fails
to match — it is not an error, which is what the matcher already did (`bb` is not numbered
by `^\(\(a\)\|b\)\2$`). `Parser::alt` now accumulates `closed` across the branches and
installs the union afterwards; the reset at each `\|` stays. Tests:
`a_reference_after_a_closed_alternation_is_valid`, the golden cases
`nl-bre-backref-after-alternation` and `-alternation-star`, the errors case
`nl-err-regex-backref-branch`, and two matrix rows.

**2. An interval must be able to meet its minimum with empty iterations.** The guard that
stops a nullable body looping forever (`stop when an iteration starts where the previous one
started`) applied even while the required count was unmet, so `^\(b*\)\{2\}\1$` and
`^\(a\?\)\{2\}\1$` refused the empty line, which POSIX and the reference accept. The guard
now applies only once `min_left` is 0; while the minimum is outstanding an empty iteration
is allowed and costs one of the required repetitions, so the walk is still bounded (500 of
them are matched in 0.00 s here, where the reference needs 0.7–1.5 s for 1000 and gives up
past 5000). Tests: `an_interval_meets_its_minimum_with_empty_iterations`, the golden cases
`nl-bre-empty-iterations` and `-optional`, and a matrix row.

### Comparing random patterns with the reference

`nl-bre-fuzz.py <seed> <count>` (the reviewer's tool, not committed)
generates random back-reference BREs and runs `nl -bp<pattern>` from the host (9.4, the same
as the pinned container) and from our release binary over the 63 strings over `{a,b}` up to
length 5, printing the lines only one of them numbers. Before this round's fixes: 16
differences over 1200 patterns, of which 7 were the two rules above and 9 the glibc cases.
After:

| seed | patterns | differences | all of them "only we number", except |
|---|---|---|---|
| 1 | 400 | 5 | — |
| 2 | 400 | 3 | — |
| 3 | 400 | 1 | that one also has two lines only *GNU* numbers (below) |
| 4 | 400 | — | the **reference** ran over 180 s on `^\([ab]\{1,\}\(.\?\)\{1,\}\)\+\([ab]\{1,\}\|\2\)`; we answer all 63 lines in 2 ms |
| 5 | 400 | 3 | — |
| 6 | 400 | 1 | — |
| 7 | 400 | 6 | — |
| 8 | 400 | 3 | — |

2800 patterns attempted (seed 4 stopped part way, on the reference), 22 patterns differ, and
none of them differs on a line the reference numbers in a way we cannot explain as a reading
— except the two lines `bbab` and `bbbab` of `^\(b\{0,1\}\)\+a\1\{2\}$`, which have no
reading at all: group 1 can only be `b` or empty, so after the last `a` a match may have
nothing or an even number of `b`'s. `bbab` and `bbbab` end with one `b` after the `a`;
`bbabb` (which both number, with group 1 = `b`) and `ba` (which only we do, with group 1
empty) are the valid ones. Those two lines are glibc inventing a match — deviation 5, first
family.

Every other remaining difference is glibc missing a match that exists — deviation 5, second
family. `cargo test -p applet-nl --lib -- --ignored --nocapture
the_witnesses_for_the_matches_glibc_misses` prints, for each, the text our matcher had bound
to every group when it accepted; that is the assignment, and the matcher only accepts when
every `\N` consumed exactly the text recorded for group N. The ones checked:

- `^\([^a]\|[^a]\{2\}\)\{2\}\1\{2\}$` on `bbbb` — group 1 = `b`; two iterations give `bb`,
  `\1\{2\}` gives `bb`.
- `^a\(b\+\)\{1,\}\1\{2\}$` on `abbbb` — group 1 = `b`: iterations `b`,`b`, then `\1\1`.
- `^\(b*\)\{2\}\1$` on `b`, `bb`, `bbb` — group 1 = `ε`: the b's go in earlier iterations,
  the last one is empty, `\1` is empty.
- `^\(a\?\)\{2\}\1$` on `a`, `aa` — group 1 = `ε` for `a`; for `aa`: iteration `ε`,
  iteration `a`, `\1` = `a`.
- `^b\(\([ab]\?\)\+\2b\)*$` on `bab`, `bbab`, `bbbab` — group 1 = `ab`, group 2 = `ε`
  (the `\+` over `[ab]\?` runs `a` then empty), then `\2` = ε and `b`.
- `^[^a]*\(\(a\{0,1\}a\{0,1\}a\{0,1\}\)\{1,\}\(.\{1,\}[ab]\|[^a]*\2\{1,\}\)*.\)\{0,1\}$`
  on ``, `a`, `aa`, `aaa` — group 1 = the whole tail, groups 2/3 = ε.
- `^.\{2\}\(.[ab]\+\)\{1,\}\(\(\1a\{0,1\}\|\1\?\)\{1,\}b\?\(\3\3*\)\{1,\}\)$` on
  `aaaa`… — `.{2}` then group 1 = `aa`, the rest ε.
- `a\(b\{1,\}b*\)\{1,\}\1\{2\}$` on `abbbb` — group 1 = `b`.
- `^\([^a]\{0,1\}\)\{1,\}\1$` on `b` — group 1 = ε (the `b` is an earlier iteration).
- `[ab]\+\(\(b*\)\?\2\+\)\+` on `a`,`aa`,… — groups 1 and 2 = ε.
- `^\(b\{0,1\}.[^a]*\)\{1,\}\1\+[^a]*$` on `abb`,… — iterations `a`,`b`, then `\1` = `b`.
- `^\(b\{0,1\}\)\+a\1\{2\}$` on `ba` — group 1 = ε.
- `\([ab][^a]\(b*\|[ab]\+a\)\+\)*\(bb\)…` on `aabb` — group 3 = `bb`, group 4 = ε.
- `\(aa\?\)\+b\{1,\}\1$` on `aabaa` — group 1 = `aa`: iterations `aa`,`ε`, then `b`, then
  `\1`.
- `b\([ab]\+\)*\(\(b\1\{2\}\|.\?\)\{2\}[ab]\?\3\)\{2\}$` on `aaab`,… — groups 2, 3 = ε.
- `\(\(a\{0,1\}b\?\|[^a]*\)[ab]\(\2\{1,\}\2\{2\}\)\{1,\}\)\{2\}` on `aa`,… — group 1 = `a`,
  groups 2, 3 = ε.
- `a\{1,\}\(a\{2\}\|.\{0,1\}\)\{2\}\1\{2\}` on `a`,… — group 1 = ε.
- `\(.ab\{0,1\}\|\(.*.\)\)\{1,\}\1\+` on `baba`,… — group 1 = `ba`, group 2 unset.
- `^\(b\{0,1\}.\{2\}\([^a]\|[ab]\?\)\{2\}\|a*\)\(\2\|b\)\+\3\{0,1\}$` on `aa`,… — group 1
  = `aa`, groups 2, 3 = ε.
- `\(\(.\{0,1\}.*[ab]\{1,\}\|[^a]*\)\{2\}a\{1,\}\)\+\2\+$` on `a`,… — group 1 = `a`,
  group 2 = ε.
- `^b.\(\(a\{0,1\}\|.\?[^a]\+\)\?\(\2\2\{2\}b\?\|b.\)\+\)\?` on `ba`,… — all groups ε.
- `\(\([^a]\?\)\+\2\{2\}b\)\{2\}[ab]$` on `abba`,… — group 1 = `b`, group 2 = ε.
- `\(a\{0,1\}a\{0,1\}\|b\?\)\{2\}\(\(.\+\1\+\)\+\)\{1,\}` on `a`,… — group 1 = ε,
  groups 2, 3 = `a`.
- `a\(a\{0,1\}\)\(\(\1\1\?\1\+\|b.\)*[ab]*[ab]\?\)\{2\}$` on `a`,… — groups 1, 2, 3 = ε.

All of them are the same shape: a **repeated group whose iterations can be empty, followed by
a reference to it**. That is why the family is worth recording rather than each instance;
none of them is in the matrix or the golden suites (the matrix rows are all fixed-text
groups), and by the review's decision we keep the POSIX answer in every one.

## Section delimiters, and the state that crosses operands

`-d` sets the first delimiter; a **single byte** gets `:` appended (`-d a` makes the
pattern `a:`, `-d abc` does not — `-d abc` then reads a line of `abcabcabc` as a header,
measured). A line equal to the pattern once, twice, or three times is a footer, body, or
header line: it is printed as an empty line and selects its style. `-d` with an empty
value makes every line a normal line (`test_empty_section_delimiter`).

The line counter, the blank-line count for `-l`, and the style a section line selected are
per **run**, not per file: after `nl f1 f2`, `f2` continues where `f1` stopped, including
its style. Upstream keeps them per-file by construction; ours holds them in `NlState`
across `open_operands`.

## Line numbers: `i64`, `checked_add`, and the overflow message

`-v`/`-i` are `intmax_t`, and `nl.c` reports `line number overflow` with `error
(EXIT_FAILURE, 0, …)`: nothing more is printed and the run exits 1 — but everything
already written is written. Our `Stats::line_number: Option<i64>` mirrors that, and
`run.rs` flushes its buffer before the error record.

`-nrz` (right zero) with `-v -9223372036854775808` prints `-9223372036854775808` — the
full magnitude, no padding. Upstream's `number.abs()` gives `--9223372036854775808` (or
panics in a debug build). The digits are written from the integer into the sink
(`write_decimal`) rather than through a formatting macro, both to avoid a per-line
allocation and to keep the `i64::MIN` case obvious.

## Bytes, not characters

Every comparison and every length in this applet is in bytes: the section pattern, the
number separator (`nl -s ':-:'` pads an unnumbered line with 9 spaces — 6 for the field
plus the 3-byte separator, measured), the style character, the BRE (translated to a
`regex::bytes::Regex`, which matches bytes rather than characters, so invalid UTF-8 is
matchable — `bre.rs`), and the output, which is copied byte for byte. `invalid-utf8` and `nul-bytes` are ordinary inputs. Only the
*error messages* quote an argument as text, and there the quoting is lossy — noted at
`args::quote_value`.

## Bounded memory, and what the speed actually cost

Nothing in `run.rs` or `upstream/nl.rs` holds a line or a run of padding whose size comes
from an option: the fill is written in 4096-byte pieces from static buffers (upstream's
own cap, and the same loop), the number is formatted into the sink, and output bytes are
handed to the port in ~64 KiB batches (on a terminal a batch ends with the line — see
"The row path and the text path"; never larger either way). `nl -w 2147483647` prints 2 GiB for a line while
holding one batch (G9's `edge-huge` cases). Input is read with `Input::chunks()`; a line
is never copied unless it crosses a chunk boundary.

G10's first measurement of this applet was **x1.56** against the reference. Ablating the
pipeline piece by piece — the number formatting, the padding, even writing the line text —
changed nothing; the cost was one line at a time through `Input::lines` and one `Output`
write per line, with the sink behind a `dyn` reference so nothing inlined. The current
shape reads whole chunks (one `memchr_iter` scan per chunk rather than one per line) and
monomorphizes the loop over the two sinks. It now measures:

```
PASS nl-1: wall 32.11 ms vs GNU 45.34 ms (x0.71, max x1.5);
           RSS 4352 KiB vs GNU 1792 KiB (limit 11776 KiB)
```

(one million numbered lines, `benches/bench.yaml`, hyperfine in the reference container).
The RSS difference is the core's, not the applet's — it is the binary's static setup, and
the limit is not close.

Worth recording so nobody re-does it: `gvnix-dev` is built by `cargo xtask` into
`target/release/gvnix-dev` (a generated crate that links every applet in the tree, with fat
LTO); `cargo build --release -p applet-nl` does **not** refresh it, so timing that stale
binary makes any change look free.

`-bp` is the one flag whose cost is not ours to bound by construction: the pattern comes
from the user. The translation path inherits the regex engine's linear search; the
back-reference path is a search over the ways a group can match, bounded per line by the
step budget and the frame stack (see "Styles and POSIX BRE"), and the run stops with
`nl.c`'s message if either is reached. G10 measures the default numbering path, and `-bp`
rows are in the differential matrix, not in the benchmark.

## The row path and the text path

`Output::renders_text()` is consulted once per run: when the consumer renders our rows to
text itself (a terminal, a file, a non-gvnix program), the applet writes those bytes
directly in batches; when the consumer reads rows, each line is emitted through
`Output::line`. Both paths come out of the same `NlState::render_line` code and produce
the same bytes — G4 and G7 run every case on both (`xtask golden --force-rows`), and the
two sinks are chosen at runtime in `run.rs`. The huge-fill streaming case is the one place
where the text path is not merely faster but smaller: a row would have to be materialized.

`Output::is_terminal()` is read once too, next to that call (api-0.78, 04 §9.1), and
carried with the batch: on a terminal an **ended line** is handed over there instead of
waiting for the next 64 KiB. GNU's stdio line-buffers a terminal, so the reference shows
each line as it makes one; a batch held to its fill showed nothing while the input was
open (the paste review's interactive script, not shipped — `nl`: gnu yes, gvnix NO). Bytes
still in the middle of a line wait, as anywhere else, so a 2 GiB fill keeps streaming;
off a terminal nothing changes, which is the path G10 measures. `run.rs`'s unit tests
pin the batch itself in both wirings — the goldens cannot hold a terminal open.

## Known differences from GNU

None in behaviour. The glibc reading found while measuring for round 2 is kept as a
**deliberate deviation** (the last item of "Deliberate deviations": we implement POSIX text
equality, not glibc's approximation). Everything else is evidence that we are identical, all
of it generated from the reference:

- `tests/gnu-diff.yaml`: 80 argument vectors (every option bare and with a value, the
  combinations the spec card asks for, the rows for `-d`'s byte rule, `-l` grouping, the
  three number formats, `-p`, negative `-v`/`-i`, 16 rows for the BRE syntax and error texts
  the second review round measured, three rows for what follows a repetition, from the third,
  and two rows for the alternation and empty-iteration rules, from the fourth) × 8 input
  corpora, run as stdin **and** as a FILE operand — **1280 comparisons, all identical**
  (stdout, normalized stderr, exit code).
- `tests/golden/text.yaml`: 42 cases, recorded with `golden --record-from-gnu`, seventeen of
  them the BRE behaviours (`nl-bre-backref-dot`, `-backref-star`, `-backref-long-line`,
  `-backref-long-star`, `-backref-unset-group`, `-backref-starred`, `-backref-after-repeat`,
  `-backref-after-interval`, `-backref-after-alternation`, `-backref-after-alternation-star`,
  `-empty-iterations`, `-empty-iterations-optional`, `-plus-question`, `-buffer-anchors`,
  `-word-edges`, `-empty-range`, `-literal-brace`); G4 runs them on both output paths (84
  runs).
- `tests/golden/errors.yaml`: 67 cases (usage, missing files, directory operands, the
  overflow, six glibc `regerror` texts, action/authentication refusals, and 50
  42 `nl-order-*` cases for option values and option errors in GNU's order — **all recorded
  from GNU**, the 13 that used to be `recorded_from_gnu: false` included: api-0.81 prints
  the reference's three lines for `nl -b x -s` and both lines for `nl -Q -w x`). The two
  `--help`-after-an-error cases (`nl-order-deferred-then-help`, `nl-order-getopt-then-help`)
  take their stderr and status from GNU and pin stdout by `stdout_regex`, because that help
  is this applet's own text (deviation 1 below), as `comm-help-alone` does.
- `tests/golden/edge.yaml`: 1 case (the `-bp` search budget, `skip_gnu`) plus the 246
  cases `xtask` generates.
- `tests/golden/pipeline.yaml`: 8 pipeline cases; `tests/golden/structured.yaml`: 8
  structured cases, which is G6's and shows SKIP at M2.
- `tests/uutils.rs`: all 67 upstream tests, none excluded.
- `src/bre.rs`'s unit tests: one per row of the table in "Styles and POSIX BRE", one per
  probe in "What the third review round fixed" and in "What the fourth review round fixed",
  the 1024-pattern × 63-line cross-check of the two engines, and the 24-case witness list of
  the matches the reference misses (`the_witnesses_for_the_matches_glibc_misses`, ignored, it
  prints rather than asserts).

Three **cost** differences, all deliberate and all recorded here rather than hidden:

1. **The row path is not bounded the way the text path is.** A row holds its line, so with
   `-w` huge and a consumer that reads rows, one row contains the whole padding — the text
   path streams it. That is inherent to "a row is a value"; M3/M4 look at it again when
   there is a row-path policy to follow (the review agreed it is fine for M2).
2. **Two resource bounds on `-bp` patterns** — nesting depth at compile time, and per-line
   matcher steps and frames — where the reference has none. See "Styles and POSIX BRE" for
   what the reference itself does at those sizes (18 s for `^\(a\|b\)*\1$` over 3000 `a`s,
   and more than 120 s for eight `\(.*\)` groups over 20 characters), and what we do there:
   stop, with its own message.
3. **A long line costs memory we bound.** A `\(.*\)` over a long line keeps one frame per
   character of it on the heap; the frame cap is what stops that from growing past what the
   gate allows, and reaching it is the same error as reaching the step budget.

## Deliberate deviations (approved by Claude)

1. **`--help` and `--version` text is ours.** GNU's `nl --help` is its full option list
   and copyright block; the spec card (§6) asks for our own help that lists every in-scope
   option, and G11 checks that it does. The wording, ordering, and column layout are ours;
   the option names and value names are the reference's.
2. **No `uucore`/clap error formatting.** Where uutils would print clap's usage error we
   print the reference's message, which is what the tables above describe. This is a
   deviation from upstream code, not from GNU.
3. **FIXED by api-0.81 (was: "we report the first rejected value; `nl.c` reports all of
   them").** This item recorded that `nl -bq -nq` prints two lines in the reference and
   one here, and that `nl -bq --help` prints the style error, then the help, and exits
   **0** — where we stopped at the style error with exit 1 and added a `Try` line the
   reference does not print there. The core added what the applet needed (`UsageError::deferred
   `/`chain`, `AppletImpl::GETOPT_CONTINUES`, `ParseFailure::DisplayAfter`, 04 §2) and this
   round takes it: all three shapes are now the reference's bytes, recorded from GNU
   (`nl-order-two-deferred-values`, `nl-order-style-*`, `nl-order-format-*`, `nl-order-*-
   *-then-help`). Kept as a numbered item so "the last item" below still means deviation
   5; nothing here deviates from GNU any more on this point.
4. **A getopt error is found before any value, by the core — FIXED for this applet by
   api-0.80.** This used to read "every applet behaves the same (`fold -w x -Q` does),
   and Claude owns that one"; the core added the opt-in (`AppletImpl::OPTIONS_IN_ORDER`,
   `ParseCtx::options_cut`, 04 §2) and this applet takes it: `nl -w0 --he` and `nl -bq
   -X` now print the value error first, as the reference does (the
   "In-loop and post-loop checks (api-0.80, api-0.81)" section above is the split). The
   two shapes that used to stay one line short of the reference — a print-and-continue pair
   like `nl -b x -s`, where the core did not also print its own getopt error, and a value
   error *behind* the failing option (`nl -Q -w x`), which the cut stopped the applet from
   seeing — are FIXED too, by the same opt-in plus `GETOPT_CONTINUES` (nl.c:572-574 only
   sets `ok`; the core reads on with `OptTable::check_all` and calls `parse()` again on what
   the loop read after the last fault). All of them are recorded from GNU now.
5. **A glibc back-reference answer we do not copy** (decided in the third review round).
   Where a pattern has two or more groups that can match the empty string, each followed by
   its own back-reference, and **no** assignment of texts satisfies text equality, the
   reference still reports a match. We keep the POSIX reading: `abc` has no split into
   `X1 X2 X1 X2`, so glibc is wrong there — its answer comes out of the subexpression
   constraint machinery it runs patterns with back-references through. Measured with `-bp` in
   the pinned container, and the same here:

   | pattern | line | the reference | here |
   |---|---|---|---|
   | `^\(.*\)\(.*\)\1\2$` | `a`, `ab`, `abc` | numbers them | does not |
   | `^\(.*\)\(.*\)\(.*\)\1\2\3$` | `a`, `ab`, `abc`, `aaaa…ab` (41) | numbers them | does not |
   | `^\(b*\)\(b*\)\1\2$` | `b` | numbers it | does not |
   | `^\(a*\)\1$` | `a` | does not | does not |
   | `^\(a\)\(b*\)\1\2$` | `ab`, `abb` | does not | does not |
   | `^\(.*\)\(x\)\1\2$`, `^\(x\)\(.*\)\1\2$` | `xa` | does not | does not |
   | `^\(.*\)\1$` | `a`, `ab`, `abc` | does not | does not |

   So the laxity needs two or more back-references and groups that are all empty-able: with
   one group, or with a group of fixed text, glibc is as strict as we are. The smallest case
   is `nl -bp'^\(.*\)\(.*\)\1\2$'` on the line `a`. The review: "that is a glibc
   back-reference bug, and we don't copy it". Nothing asserts the glibc reading anywhere, and
   the matrix's BRE rows keep a fixed text in the group (`\(a\)*\1`, `\([ab]\)\1*c`,
   `\(a\|b\)\{2\}\1`), where the two agree; the cases that differ are listed here so nobody
   rediscovers one of them as a regression.

   The same machinery goes the **other** way too, measured with the random-pattern comparison
   of the fourth round: where a group is *repeated* and can produce an empty range, glibc
   re-matches the group's text against the original pattern and so **misses** matches that
   exist. `^\(b*\)\{2\}\1$` refuses `b`, `bb`, `bbb`, `^\(a\?\)\{2\}\1$` refuses `a`,
   `^\(a*\)\{2\}\1$` refuses every line but the empty one, and
   `^\([^a]\|[^a]\{2\}\)\{2\}\1\{2\}$` refuses `bbbb` — in each case an assignment of
   texts satisfies text equality, as the witnesses in "Comparing random patterns with the
   reference" spell out: for `bbb`, group 1 = `ε` (two empty iterations, all the `b`'s in an
   earlier one), and `^\([^a]\|[^a]\{2\}\)\{2\}\1\{2\}$` on `bbbb` is group 1 = `b`. POSIX
   text equality accepts all of them, so we do, and the review's decision was to keep that.
   The two directions of this deviation never show up in the matrix or the golden suites:
   every recorded case there has a fixed-text group or an assignment both engines find.

## Open questions for review

None. The question this file carried into the third round — glibc's "match" for a pattern of
two or more empty-able groups and their references — is decided and recorded as deviation 5
above, with the smallest case; the fourth round's random-pattern comparison found the other
half of the same deviation (glibc's "no match" where an assignment exists), and the review
kept the POSIX reading there too. The three from the first round stay answered: the BRE
corners are implemented rather than approximated, the row-path bound is fine for M2 and is
recorded as a known cost difference, and the shape of a failure that ends the run (flush, one
error record, exit 1) is the agreed one — which is why the search bounds take that shape too.

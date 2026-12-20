# `fmt` — Applet Spec Card

> Source of truth for scope. Read together with [08-qwen-applet-playbook.md](../08-qwen-applet-playbook.md), [04-linkage-contract.md](../04-linkage-contract.md) and [05-gates.md](../05-gates.md).

| Key | Value |
|---|---|
| Owner | Qwen |
| Milestone | M5.8 (batch 7) |
| Kind | Transform |
| Input | Either |
| Output | text rows |
| Compatible with (`gnu_ref`) | GNU coreutils 9.4 |
| Upstream (`upstream`) | uutils/coreutils `src/uu/fmt` @ `dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69` (tag 0.12.0; `vendor/uutils-coreutils/src/uu/fmt`, vendored 2026-12-06) |
| Platforms | portable |
| `bounded_memory` | true |
| Input ports (`AppletMeta.inputs`) | `in` (stdin / operands) |
| Output ports (`AppletMeta.outputs`) | `out`, `err` |
| Initial version | 0.1.0 |

## 1. Purpose

Refill paragraphs: join the lines of each paragraph and break them again to fit a width,
choosing the breaks for the whole paragraph (GNU's optimal line breaking, not greedy:
pitfall 3). Blank lines, indentation and (by default) the spacing between words are kept.

Template: `applets/fold` (merged; a width-driven text filter: files or stdin through the
core, `-w`, the `-WIDTH` short form). Memory is bounded the way GNU bounds it: a paragraph is
formatted in chunks of at most 1000 words / 5000 characters (pitfall 4), so a 50 MB
paragraph never sits in memory; a single long word is passed through as it streams.

## 1.1 Upstream reuse (08 §1.1)

- **Source:** `vendor/uutils-coreutils/src/uu/fmt/`. Reuse is the first choice:
  `parasplit.rs` (lines → paragraphs → words, prefix and indentation rules, sentence ends)
  and `linebreak.rs` (the Knuth-Plass style break search, GNU's cost function) are
  approach 1/2; adapt the I/O of `fmt.rs`. Where it differs from GNU 9.4 on a `gnu-run`
  check, GNU wins and `UPSTREAM.md` says what changed (check especially pitfalls 4, 9 and 10:
  the chunking limit, the tab rule, the -t continuation indent).
- **Tests:** `vendor/uutils-coreutils/tests/by-util/test_fmt.rs` and `tests/fixtures/fmt/`:
  port every test or exclude it in `UPSTREAM.md` with the reason.

## 2. Flags — in scope

Implement **all** of these exactly as GNU does, unless the row says otherwise.

| Flag / operand | Meaning / notes |
|---|---|
| `FILE…` | operands, in order; none or `-` is stdin |
| `-w, --width=WIDTH` | maximum line width, default 75, at most 2500 (pitfall 1) |
| `-WIDTH` | `-w WIDTH`, only as the **first** option (pitfall 1) |
| `-g, --goal=WIDTH` | goal width, default 93% of the width (`75` → 69), at most the width |
| `-p, --prefix=STRING` | reformat only lines beginning with STRING (after leading blanks) and put it back (pitfall 7) |
| `-s, --split-only` | split long lines, never join (pitfall 8) |
| `-t, --tagged-paragraph` | the first line's indentation differs from the second's (pitfall 6) |
| `-c, --crown-margin` | keep the first two lines' indentation (pitfall 6) |
| `-u, --uniform-spacing` | one space between words, two after a sentence (pitfall 5) |
| `--help`, `--version` | `--help`: GNU's text; `--version`: gvnix's (`NAME (gvnix VERSION)`, the GPL licence line; never GNU's copyright or authors, 08 §2) |

## 3. Flags — out of scope (pilot)

None. Every GNU option for this command is in scope.

## 4. Schema

Text schema `gvnix.text@1` → `{ line: Str|Bytes, lineno: U64 }` via `Schema::text()`. No custom fields.

### 4.1 Field activation (`present` mask)

| When | Fields present |
|---|---|
| always | line, lineno |

### 4.2 Plan lowering

`opaque`.

### 4.3 Pushdown support

None.

## 5. Actions

`manifest()` must list every distinct action below; `actions()` must implement exactly this mapping. Each row needs a G3 unit test and a G8 golden case.

| When (args) | Action | Class | Resources / attrs |
|---|---|---|---|
| always | `fmt.read` | Read | Path(each FILE) or Stdin |

## 6. Platform notes

Portable: text in, text out. Widths are counted in **bytes** (GNU 9.4's fmt is not
multibyte-aware, pitfall 11), with tab stops every 8 columns.

The five `src/platform/` files are mandatory even if empty (04 §6).

## 7. Pitfalls (GNU behaviours to match; measured with GNU coreutils 9.4 in the reference image, 2026-12-06)

1. **Widths:** `-w 2501` → `fmt: invalid width: ‘2501’: Numerical result out of range`,
   exit 1 (`2500` works); `-w x` / `--width=x` / `--goal=x` → `fmt: invalid width: ‘x’`;
   `-w -5` → `invalid width: ‘-5’`; a goal above the width (`-w 50 -g 51`, `-g 76` with
   the default width, `-w 10 -g 20`) → `fmt: invalid width: ‘51’: Numerical result out of
   range` (it names the goal). `-w 0` and `-g 0` are accepted (every word on its own line).
   `-30` is `-w 30` only as the first option: `fmt -w 30 -40` → `fmt: invalid option -- 4;
   -WIDTH is recognized only when it is the first` / `option; use -w N instead` (two
   lines) + `Try 'fmt --help' for more information.`, exit 1; `-40w` → `invalid width:
   ‘40w’`; the last `-w` wins (`-12 -w 20` is width 20).
2. **Paragraphs:** a paragraph ends at a blank line (a line of only blanks is written as an
   empty line), at a change of indentation (pitfall 6), and at the end of the input. `short\n
   lines\nhere\n\nnew para\nline` → `short lines here`, ``, `new para line`. Blank lines are
   all kept (`aaa bbb\n\n\n  \n\nccc` keeps four empty lines). Trailing blanks are dropped; a
   last line without a newline gets one; empty input gives no output.
3. **Optimal breaks**, not greedy: `fmt -w 20` of `aaaa bb cc dddddd e ffff ggg hh iiiii jjj
   kk l mmmmmm nn ooo pppp qq rrrrr s ttt` → `aaaa bb cc dddddd` / `e ffff ggg hh iiiii` /
   `jjj kk l mmmmmm nn` / `ooo pppp qq rrrrr` / `s ttt` (greedy would put `e` on line 1).
   Lines aim at the goal width: `seq 1 40 | tr '\n' ' ' | fmt` → a 71-column first line
   ending in `27`; `-w 40 -g 40` → lines ending in `16`, `29`, `40`. Also `-c -w 8` of `aaa
   bbb ccc ddd eee` → `aaa` / `bbb ccc` / `ddd eee` (a short first line is cheaper).
4. **Long paragraphs are formatted in chunks** (GNU's `MAXWORDS` 1000 / `MAXCHARS` 5000):
   2000 lines of `abcd efgh` joined into one paragraph come out as 285 lines in which every
   70th or so line is 74 columns instead of 69 (each chunk's last line is not stretched to
   the goal); `-w 2500` gives 2339-column lines. A word longer than the width is written on a
   line of its own, whole (a 100 000-byte word → one 100 001-byte line, also with `-s`).
5. **Spacing:** by default the spaces between words inside a line are kept (`a  b   c. d
   e.  f` is unchanged); where lines are joined, the line end becomes one space, or two after
   a sentence end. A sentence ends with `.`, `?` or `!`, optionally followed by closing `)`,
   `]`, `'` or `"`, at the end of a line or before two spaces: `a  b   c.\nd e` → `a  b   c.
   d e`. `-u` makes every gap one space and every sentence gap two: `a b c.  d e?  f g!  h)
   i.  j`; `Mr. Smith. e.g. this` (one space after each period in the input) stays one-spaced
   under `-u`; `end:`, `q"` are not sentence ends, `x.)` is.
6. **Indentation:** default: lines of one paragraph share an indentation; a line indented
   differently starts a new paragraph (`  indented line one\n  indented two\nnot indented`
   → `  indented line one indented two`, `not indented`; `first line\n    second indented
   more\n    third` → `first line`, `    second indented more third …`). `-c`: the first
   two lines' indentations are kept (first line, then the rest at the second line's), a
   third different indentation starts a new paragraph (`  a\n    b\n      c` → `  a b`,
   `      c`). `-t`: like `-c`, but when the first two lines have the **same** indentation
   the first line is a paragraph of its own (`  a\n  b` stays two lines); a **one-line**
   paragraph continues at indentation 3 if its first line is not indented (`one two three
   four five six seven`, `-t -w 12` → `one two` / `   three` / `   four` / `   five six` /
   `   seven`), else at 0 (`  aaa bbb ccc ddd eee`, `-t -w 10` → `  aaa` / `bbb ccc` / `ddd
   eee`). `-c` on a one-line paragraph continues at its own indentation.
7. **`-p STRING`:** only lines that start with STRING after optional leading blanks are
   formatted; the others are copied unchanged and end the paragraph (`# a …` lines formatted
   with `# `, `plain line here` copied, `# ten` a new paragraph); the leading blanks and the
   prefix are put back on every output line (`  > aaa bbb ccc …` with `-p '>' -w 12` → `  >
   aaa bbb` …); `-p '>'` does not join `> a b` / `> c d` with `>> e f` (`> a b c d`, `>> e f`); `-p '# '` does not match `#one`. A line of just the prefix (`#`) is a blank
   line for the paragraph rules and is written as `#`. `-p ''` is the default behaviour.
8. **`-s`:** long lines are broken, short ones never joined (`aaa\nbbb` stays); the
   continuation lines take the line's indentation (`  aaa bbb ccc ddd eee`, `-s -w 10` →
   `  aaa` / `  bbb ccc` / `  ddd eee`); spacing is kept as typed (`x   y` stays) unless
   `-u`; trailing blanks are dropped (`x  ` → `x`).
9. **Tabs:** a tab inside a line is kept as typed (`ab\tcd` unchanged; under `-u` it becomes
   one space) and counts to the next multiple of 8 for the width. Indentation is measured in
   columns; it is **written with tabs** (every 8 columns) once a tab has been read earlier in
   the same file, else with spaces: ` \taaa bbb` → `\taaa bbb`; `a\tb\n\n        x y` →
   `\tx y` for the second paragraph, but `        x y\n\na\tb` keeps the 8 spaces (the tab
   comes later), and `fmt t s` (a tab in `t` only) keeps `s`'s spaces (the rule restarts
   for each file).
10. Other bytes are part of words: `\r` (`a b\r\nc d\r\n` → `a b\r c d\r`), form feed
    (`one\n\fpage\ntwo` → `one \fpage two`), NUL (`a\0b c` unchanged).
11. **Bytes, not characters:** `éé éé` (9 bytes, 5 characters) with `-w 6` → two lines (`éé`
    / `éé`); `-w 10` keeps it on one line. The same in C and C.UTF-8.
12. **Errors:** a missing file → `fmt: cannot open 'nope' for reading: No such file or
    directory` (the name in **ASCII** quotes, shell-escaped: `'a b'`), the other files still
    formatted, exit 1; a directory → `fmt: read error` (no name), exit 1; a write error →
    `fmt: write error: No space left on device`, exit 1. Unknown option: `fmt: invalid
    option -- 'x'` + `Try 'fmt --help' …`, exit 1.

When in doubt: `cargo xtask gnu-run fmt -- <args>`. GNU's output wins.

## 8. Required golden cases

These case ids must exist (G4/G6/G8 check them by id). Record the expected output from GNU (`--record-from-gnu`), except for `structured (skip_gnu)` cases.

| Case id | What it covers | Suite |
|---|---|---|
| `fmt-default` | a few paragraphs of prose, default width | text |
| `fmt-width` | `-w 30`, `-30`, `-w 0` | text |
| `fmt-goal` | `-w 40 -g 40`, `-g 30` (pitfall 3) | text |
| `fmt-optimal` | the `-w 20` example of pitfall 3 | text |
| `fmt-paragraphs` | blank lines, blank-only lines, indentation changes (pitfalls 2, 6) | text |
| `fmt-long-paragraph` | 2000 joined words (pitfall 4) | text |
| `fmt-long-word` | a word longer than the width, with and without `-s` | text |
| `fmt-uniform` | `-u` and the sentence ends of pitfall 5 | text |
| `fmt-spacing` | default spacing kept, joined line ends (pitfall 5) | text |
| `fmt-crown` | `-c` cases of pitfall 6 | text |
| `fmt-tagged` | `-t` cases of pitfall 6, both one-line forms | text |
| `fmt-prefix` | `-p '# '`, `-p '>'` with indentation, a bare prefix line (pitfall 7) | text |
| `fmt-split-only` | `-s` (pitfall 8) | text |
| `fmt-tabs` | pitfall 9, including two files | text |
| `fmt-odd-bytes` | `\r`, form feed, NUL (pitfall 10) | text |
| `fmt-utf8-bytes` | pitfall 11 | text |
| `fmt-no-newline` | a last line without newline; empty input | text |
| `fmt-bad-width` | every width message of pitfall 1 | errors |
| `fmt-width-not-first` | `-w 30 -40` (pitfall 1) | errors |
| `fmt-missing` | a missing file among good ones (pitfall 12) | errors |
| `fmt-dir` | a directory operand (pitfall 12) | errors |

The scaffold also generates the standard cases (errors, structured, pipeline, edge); fill them in, don't delete them.

## 9. GNU differential matrix (G5)

`cargo xtask gnu-diff fmt` runs the golden set, plus:

- the corpus's prose files (and `docs/*.md`) × `-w 20|40|60|75|100` × no flag, `-u`, `-s`,
  `-c`, `-t`, `-p '# '`
- source-code comments (`-p '// '`, `-p '# '`) and mail quoting (`-p '> '`)
- the fixtures in `tests/fixtures/fmt/`

Also run the ported upstream tests (`cargo xtask uutils-tests fmt`, see §1.1).

## 10. Benchmarks (G10)

Default thresholds: wall time ≤ 1.5× GNU (gvnix's measured start-up deducted, 05 §G10), peak RSS ≤ 2× GNU + 8 MiB.

- `fmt` of a 50 MB text of prose lines (GNU 0.55 s)
- `fmt -w 60 -u` of the same text
- `fmt -s` of the same text
- `fmt` of a 50 MB file of 100-line paragraphs separated by blank lines

## 11. Allowed extra dependencies

None beyond `gvnix-applet-api` and its re-exports.

## 12. Gate checklist

Copy this into the PR. Every box must be checked (or marked n/a/waived exactly as stated here).

| Gate | Applies | Status |
|---|---|---|
| G0 Spec ready | required | [ ] |
| G1 Build (Linux + check Win/macOS) | required | [ ] |
| G2 Lint & conventions | required | [ ] |
| G3 Unit tests + ≥85% coverage | required | [ ] |
| G4 Golden text | required | [ ] |
| G5 GNU & uutils compatibility (all upstream tests ported or excluded) | required | [ ] |
| G6 Structured / SQL / routing | required | [ ] |
| G7 Pipeline & threading | required | [ ] |
| G8 Errors, exit codes, actions, auth | required | [ ] |
| G9 Robustness & fuzz (600 s) | required | [ ] |
| G10 Performance & memory | required | [ ] |
| G11 Docs | required | [ ] |
| G12 Review (Claude) | required | [ ] |

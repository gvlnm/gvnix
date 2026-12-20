# `expr` usage

`gvnix expr` evaluates its expression exactly as GNU `expr` 9.4 does, with arbitrary-precision
integers. Its result is a text row (`line`) you can filter, reformat and route. The options
every command shares (`--sql`, `--emit`, routing, ports, `explain`) are explained once in
[../USAGE.md](../USAGE.md); this page shows them on `expr`.

**`expr` takes every argument literally.** `gvnix expr -- --help` evaluates `--help` as an
expression; one leading `--` is dropped, everything else is an operand. gvnix options go after
the marker `--gvnix` ([../USAGE.md §10](../USAGE.md#10-when-a-gvnix-option-name-clashes)):

```sh
gvnix expr 1 + 1 --gvnix --emit jsonl     # {"line":"2"}
```

## 1. As GNU `expr`

```sh
gvnix expr 3 + 4                        # 7 — integers are arbitrary-precision
gvnix expr length "hello"               # 5
gvnix expr substr "hello" 2 3           # ell
gvnix expr index "hello" l              # 3
gvnix expr "hello" : "h.*"              # hello — POSIX basic regex, anchored at the start
gvnix expr "abc" : "\(b\)"              # b — the first \(…\) group's text
gvnix expr 5 '>' 3                      # 1 — 1 if true, 0 if false, empty when both are falsy
gvnix expr "a" '=' "a" | cat            # 1
```

Arithmetic is `+ - * / %` with GNU's precedence; comparisons are `< <= = >= > !=`; `match`,
`index`, `substr` and `length` are the keywords; `|` and `&` short-circuit and answer the
left operand's value or `0` when both sides are falsy. Exit status follows GNU: `0` for a
non-empty, non-`0` result, `1` for a null or `0` result, `2` for an error.

## 2. Differences from GNU

None in behaviour; the GNU-diff runs 2464 cases with 0 differences. See
[NOTES.md](NOTES.md) and [UPSTREAM.md](UPSTREAM.md) for the details.

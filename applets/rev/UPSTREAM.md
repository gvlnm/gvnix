# `rev` upstream reuse record (08 §1.1)

Upstream: uutils/util-linux `src/uu/rev` @ `bd51b51d7588b50ab80b5703497bf3a7f31bde8d` (`main`, 2026-11-01; `vendor/uutils-util-linux/src/uu/rev`). Behaviour reference: util-linux `rev` (the pinned reference is **2.39.3**, `docs/applets/rev.md` header).

Upstream's whole `rev` implementation is 60 lines: `uu_app()` (argument definitions),
`uumain()` (open each operand or stdin, report and continue), and `rev_stream()` (read until
the separator, reverse, write, handle the unterminated last line). There is one source file
and one test file (`tests/by-util/test_rev.rs`, 8 tests).

## Approach per function

| Function / item | Upstream file | Approach (verbatim / adapted / fresh) | Reason |
|---|---|---|---|
| `mod options` (`FILE`, `ZERO`) | `src/uu/rev/src/rev.rs` | verbatim | ids and names are what `--help`, abbreviations and the manifest hang off |
| `uu_app()` → `src/upstream/rev.rs::command()` | `src/uu/rev/src/rev.rs` | **adapted** (structure and every argument kept; five marked changes) | `[adapted]` `Command::new(uucore::util_name())` → `Command::new("rev")`: no uucore (04 §1). `[adapted]` `help_about!`/`help_usage!` → the same `rev.md` text as `const ABOUT`/`const USAGE`: the macros need uucore; the strings are byte-identical, and `override_usage` makes `Usage: rev [options] [file ...]` GNU's own line. `[adapted]` the positional takes `value_parser!(OsString)`: a path is bytes (04 `os_byte_paths`) and must not be required to be UTF-8. `[adapted]` `.args_override_self(true)`: getopt accepts a repeated flag (`rev -0 -0`, `-00` — checked with `cargo xtask gnu-run rev -- -00`), clap 4 refuses a second `--zero`. `[adapted]` the positional's action is `ArgAction::Append`, not `Set` — with `Set` and `args_override_self(true)` a second run of the positional replaces the first, so an option between operands drops the operands before it (`rev a -0 b` → only `b`); see "Upstream bugs found" 3. `.infer_long_args(true)` is **kept**: util-linux' `getopt_long` matches a unique prefix, so `rev --zer` works there too (`rev --zer` → NUL-separated output; `rev --0` → `unrecognized option '--0'`, which is what we print as well). `-h`/`-V`/`--help`/`--version` are not declared: the core answers those before parsing (as the `cat` applet leaves them), and util-linux has the same four, so the default is GNU's behaviour. |
| `uumain()` | `src/uu/rev/src/rev.rs` | **not copied**, re-expressed in `src/run.rs` | everything it does is I/O the stage owns: `std::fs::File::open` → `io.open_operands` (authorization, the stage input, `-`), `uucore::show_error!`/`set_exit_code` → `io.err_record`/`io.soft_error` (structured error + status, 04 §7), `std::io::stdin().lock()` → the stage's input port. The *shape* is kept: operands in order, a bad operand reported and skipped, the run continuing, status 1. |
| `rev_stream()` | `src/uu/rev/src/rev.rs` | **not copied**, re-expressed in `src/run.rs` | same loop (accumulate up to the separator, reverse, write it back with the separator only if the input had one), over `Input::chunks()`/`memchr` instead of `BufReader::read_until` on a `File`, because the stage hands out chunks and a line can span them. One buffer holding at most one line, as upstream's, and one loop for every operand (`StageIo::open_files`, api-0.13). |
| reversal of the line | `src/uu/rev/src/rev.rs` (`buf.reverse()`) | **fresh** (`src/upstream/rev.rs::reverse_chars`) | upstream reverses **bytes**; util-linux reads with `fgetwc` and reverses `wchar_t`, so every multibyte character is mangled by the upstream version. Spec card §7.1 puts character-wise reversal in scope, confirmed against the pinned reference (`printf '日本語です ok\n' | rev` → `ko すで語本日`). The fresh function is two in-place passes (reverse the bytes, then repair each character), so it needs no allocation beyond the line. |
| `test_rev.rs` (8 tests) | `tests/by-util/test_rev.rs` | **ported, all 8** | `applets/rev/tests/uutils.rs`, same names, bodies unchanged except the imports (`uutests` → `gvnix_test`). |

## Excluded upstream tests

| Test | Reason |
|---|---|
| — | none: all 8 upstream tests are in-scope behaviour and are ported (`cargo xtask uutils-tests rev`: 8 upstream, 8 ported, 0 excluded, 0 unaccounted) |

## Upstream bugs found

1. **`rev_stream` reverses bytes, not characters.** `vendor/uutils-util-linux/src/uu/rev/src/rev.rs`
   does `buf.reverse()` on the raw bytes of the line. For any multibyte UTF-8 character the
   continuation bytes end up in front, so the output is not valid UTF-8. The pinned reference
   reverses characters: `cargo xtask gnu-run rev` with `printf 'héllo wörld\n'` gives
   `dlröw olléh` and with `printf '日本語です ok\n'` gives `ko すで語本日`. Upstream's own test
   file has no multibyte case, so its suite passes either way. Pinned by
   `upstream::rev::tests::multibyte_characters_move_as_units`, which asserts that the
   byte-reversed form of `日本` is not valid UTF-8 while our output is.
2. **The `FILE` positional is `ArgAction::Set`, which cannot survive an option between
   operands.** `src/uu/rev/src/rev.rs` declares it `Arg::new(options::FILE).index(1).action(ArgAction::Set).num_args(1..)`. A `Set` argument keeps only its last occurrence, so any
   option placed between two operands ends the first run of positionals and the earlier
   operands disappear (`rev a -0 b` → `["b"]`; `rev - -0 x` → `["x"]`). A package that also
   sets `.args_override_self(true)` — which is how upstream tolerates `rev -0 -0` — gets
   that silently. util-linux' `getopt_long` permutes options and keeps every operand in
   order, and `rev` is documented to take several files, so the upstream argument cannot be
   right: with the upstream action and *without* `args_override_self`, `rev -0 -0 a.txt` is
   an error and `rev a -0 b` loses `a`. Pinned by
   `args::tests::an_option_between_operands_keeps_both_operands_in_order` and by the G5
   matrix rows `["-", "-0"]`, `["-0", "nope"]`, `["nope", "nope2"]` (270/270 identical).
   We use `ArgAction::Append`.
3. **A read error on stdin is silently ignored.** `uumain` does `let _ = rev_stream(stdin, sep);`
   for the stdin case, while an error on a file operand is reported as `cannot read {path}`
   and sets the exit code. util-linux prints something instead (`warn("%s: %ju", filename,
   line)`) and then loops; see NOTES.md, "GNU hangs". We report either way.

None of these is fixed by copying upstream: 1 and 2 are why the reversal is fresh code and
why the positional's action is changed, and 3 is why the stage's own error handling is used
for both inputs.

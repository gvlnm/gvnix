# `dirname` changelog

## 0.1.1 — unreleased

- `describe()` now puts `lineno` in the presence mask when the caller reads it (`req.fields`:
  an `--emit 'fmt:{lineno}'` template or a routing condition naming it). The core delivered
  the template's fields as requirements all along; the mask ignored them, so
  `dirname … --emit 'fmt:{lineno:>2}: …'` (dirname's own USAGE.md example) failed at plan
  time with "field 'lineno' is not computed with these arguments" while `--select lineno`
  computed it. The rows reach the query stage as full `gvnix.text@1` rows and the core
  numbers them, so the demand can be honoured. Without such a demand the mask is §4.1's
  exactly (`--emit jsonl` asks for `Need::All`): `lineno` is still never computed on its
  own. Spec card §4.1 updated (docs/applets/dirname.md); golden `dirname-fmt-lineno`.

## 0.1.0 — unreleased

- First implementation (M2). Strips the last component from each NAME operand, matching GNU
  coreutils 9.4 exactly: trailing slashes are removed first, a trailing `.` component goes
  with its slashes (`foo//.` → `foo`), a middle `.` stays (`foo/./bar` → `foo/.`), a name
  without a slash gives `.`, an all-slash name gives `/`, and the empty name gives `.`.
- `-z, --zero` ends each output row with NUL instead of a newline; `--help` and `--version`
  print and exit 0. Every usage error is GNU's text with GNU's exit code 1
  (`USAGE_EXIT = 1`, which is what GNU `dirname` uses), including `missing operand`.
- Arguments follow GNU's optstring `z` (not `+z`, unlike `basename`): options are recognised
  anywhere, `--` ends option processing, and unambiguous long abbreviations (`--z`, `--zer`)
  are accepted. `-h`/`-V` are rejected, as in GNU 9.4.
- Reuses upstream uutils coreutils `dirname_string_manipulation` verbatim
  (`src/upstream/dirname.rs`); `command()` starts from upstream `uu_app()`. See UPSTREAM.md.
- Actions: one action, `dirname.compute` (class `Read`, no resources — the applet never
  touches the file system). Schema: `gvnix.text@1` with only `line` present; plan lowering
  `opaque`, no pushdown.
- Tests: 31 golden text cases, 18 errors cases, 11 pipeline cases, a 62-row GNU differential
  matrix, the generated edge suite and 600 s of fuzzing, plus 21 of the 23 upstream uutils
  tests ported verbatim (the two `#[cfg(windows)]` ones are excluded: Windows separators are
  deferred, spec card §6).

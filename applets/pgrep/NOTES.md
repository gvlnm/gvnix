# `pgrep` notes

## Known differences from GNU

1. **A pattern that ends right after a bracket opener.** `pgrep '['` and `pgrep '[^'` print
   `pgrep: regex error: Unmatched [, [^, [:, [., or [=`, where the reference prints
   `pgrep: regex error: Invalid regular expression`: glibc answers `REG_BADPAT` for those two,
   while the core's engine classifies them as an unterminated bracket
   (`crates/gvnix-applet-api/src/gnu/posix_regex.rs:168-170`). Measured in the pinned container;
   every other invalid pattern agrees — `[!`, `[]`, `[a`, `[abc`, `[a-`, `(`, `)`, `{1}`, `a\`,
   `[z-a]`, `a{2,1}` are matrix cases that print the same bytes on both sides. The ask is
   CONTRACT_REQUEST.md §1. The goldens carry both texts (`pgrep-err-regex`, hand-written), and
   `applets/pgrep/tests/procdiff.yaml` says at its `err-regex` case why these two are not in the
   matrix.
2. **`--signal <bad>` followed by an option the core refuses.** `pgrep --signal BOGUS x` prints
   `Unknown signal "BOGUS".` and the usage, unprefixed, status 2, exactly as the reference does
   (`pgrep.c:922-924` is a plain `fprintf`, not `error()`); `pgrep --signal BOGUS -Q` prints
   `pgrep: Unknown signal "BOGUS".` — the same message with the prefix the core adds, where the
   reference still has no prefix. The applet cannot print from `parse()`, so the message is
   printed by `run()` (deviation 4), and api-0.80 then wants the applet's own `UsageError` for
   the options read before a core option error, which the core renders prefixed. Both lines are
   status 2 and both carry the same usage text; only the prefix differs, and only when a second,
   later, bad option is present. Measured with
   `cargo xtask gnu-run pgrep -- --signal BOGUS x` and `-- --signal BOGUS -Q`; the second is a
   differential case (`err-signal` covers the first, `err-option` the core's own text). The ask is
   CONTRACT_REQUEST.md §2.

## Deliberate deviations (approved by Claude)

1. **The pilot's out-of-scope flags are refused, not obeyed** (spec card §3): `-w`, `-F`, `-L`,
   `-r`, `-A`, `-O`, `--cgroup`, `--ns`, `--nslist`, `-H`, `-q`. They are declared — so `--help`
   lists them, as G11 asks, in procps' order — and `parse()` answers
   `pgrep: option '-w' is not supported by gvnix yet` with the usage text, status 2. The
   reference acts on them instead (`-F` reads a pid file, `-r` filters run states, `-O 5` selects
   older processes), so this is an observable difference by design, and it is why the matrix
   carries no case with those flags. Three goldens pin the message shape
   (`pgrep-err-unsupported-short`, `-value`, `-long`);
   `args::tests::every_spec_is_declared_and_has_a_handler` checks all eleven rows of `SPECS` so a
   declared flag can never answer a different text or reach `run()`.
2. **`-c` is a text rendering, so structured output gives the rows.**
   `pgrep -c sleep --emit jsonl` prints one record per match, not `{"count":N}`; `--select` and
   `--sql` likewise ignore it. `proc.process@1` has no count field, and the count is what the
   text formatter prints for `-c` (`text::TextFormatter`, and `header_without_rows` for the zero
   case, which is how procps prints `0` and exits 1). `plan::present_fields` leaves `-c` out of
   the mask, as card §4.1 says.
3. **`-a`'s describe mask presents `state` and `comm` as well as `args`.** procps' command-line
   conversion falls back to `[name]`, and to `[name] <defunct>` for a zombie, when the command
   line is empty (`fill_cmdline_cvt`, library/readproc.c:946-952; `escape_command` with
   `ESC_BRACKETS | ESC_DEFUNCT`, library/escape.c:130-157). Those two fields are what that text
   is made of, so a run that can print `-a` carries them; no other flag's mask changes. Pinned by
   `pgrep-describe-list-full` and `plan::tests`.
4. **`--signal` is parsed and then forgotten.** pgrep sends nothing (that is pkill's job), but the
   reference validates the name in its option loop and pgrep's status for a bad one is 2, so the
   option is declared, read, and its error reproduced — `Unknown signal "foo".` plus the usage
   text, status 2, with no `pgrep: ` (pgrep.c:922-924) — rather than refused as unsupported. The
   message is written by `run()` from `PgrepArgs::signal_error`, because `parse()` has no output
   and the core would prefix a `UsageError` (known difference 2, CONTRACT_REQUEST.md §2); the
   option loop ends there, so the value is never kept and nothing after it is read. Pinned by
   `run::tests::an_unknown_signal_is_the_message_and_the_usage_with_no_prefix`,
   `args::tests::echo_and_signal_are_read_and_forgotten`, the ported `test_invalid_signal` and the
   differential case `err-signal`.
5. **`-a` outranks `-l`, and `-c` outranks both.** procps keeps `--list-name` and `--list-full` in
   two variables (`opt_long`, `opt_longlong`) but picks the printed string with
   `if (opt_longlong) cmdoutput = CMDLINE; else cmdoutput = CMD;` alone (pgrep.c:745-749), so
   `-l -a` and `-a -l` both print the command line; `select_procs`' `switch (opt_ct) case 'c':` /
   `case 'l':` / `case 'a':` (pgrep.c:1159-1179) is the same shape for `-c`. `text_kind` is that
   precedence (`lib.rs`). Measured with `cargo xtask gnu-run pgrep -- -l -a -f .` and
   `-- -a -l -f .`; pinned by `run::tests::list_full_wins_over_list_name_in_either_order`, the
   goldens `pgrep-list-name-full`/`pgrep-list-full-name` and six differential cases
   (`list-name-full`, `list-full-name`, the pair on the container's `sleep` set, and the pair
   under a narrowing flag: `-a -l -n` and `-l -a -v`).
   The describe mask is unaffected: `-l -a` still presents `state`, `comm` and `args`
   (`plan::present_fields`, `plan::tests::list_name_and_list_full_add_their_field_only`).

## Open questions for review

1. Deviation 2: if a structured count is wanted, what shape it has — there is no field for it in
   `proc.process@1`, and adding one to a shared schema is a contract change, not an applet one.
2. CONTRACT_REQUEST §1: whether the shared engine grows `REG_BADPAT` and the one-branch rule for
   a bracket with no content. If it does, `find`'s local mapping of the whole `Bracket` class
   (`applets/find/src/re.rs:31-35`) should be looked at too, and the two patterns can join
   `tests/procdiff.yaml`.
3. Deviation 3 widens a describe mask past the fields a run's *rows* name. It is what procps' text
   needs; if the reviewer would rather the mask stayed exact, the fallback text has to be built
   from something else, and `-a` would print `[name]` without the state that decides it.
4. Deviation 5 reads `-a`'s precedence over `-l` from `select_procs`, and the `Want` a run asks
   the process table for from the query's present fields (`run.rs`, `exe`/`cwd`/`wchan`). Both are
   the reading the reference's C gives; a second reader should glance at the two `if`s in
   pgrep.c:745-749 and 1159-1179 and confirm the same thing.

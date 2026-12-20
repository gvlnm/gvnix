# `chgrp` notes

Everything claimed below was measured, in the pinned reference container
(`cargo xtask gnu-run chgrp -- …`, `cargo xtask gnu-diff chgrp`,
`cargo xtask golden chgrp --record-from-gnu`) or on the host against the host's GNU 9.4
(`/usr/bin/chgrp`, coreutils 9.4 — the same release the container pins). Source references
are to the unpacked GNU 9.4 tree, by file and line.

## Known differences from GNU

- `--help` and `--version` print gvnix's text, not GNU's. The option set is GNU's (card §2),
  but the wording of the usage lines and the version string are the applet framework's, as
  in every applet. Every *other* output — the report lines, the diagnostics, the exit
  statuses — is GNU's, byte for byte: `cargo xtask gnu-diff chgrp` compares 176 cases over
  both corpora and reports 0 different.
- Nothing else. The empty GROUP, the `-R --dereference` contradiction, the refusal forms
  (`--preserve-root`, an unreadable directory, a missing operand), the invalid-group
  spellings and the report lines (`retained`, `changed … from … to …`, the short `failed to
  change … to …` form when the attributes were not read) are the reference's own, recorded
  with `--record-from-gnu`, never written by hand.

One shape is deliberately not compared, for a measured reason rather than a difference:
`-v` combined with `-H` or `-L` over a link that cannot be dereferenced. There the
reference reports a group read from an uninitialized `struct stat`
(`chown-core.c:399-410`: `file_stats = &stat_buf` on the failure path), which differs from
run to run; the deterministic shapes are golden cases (`chgrp-h-symlink`,
`chgrp-R-L`, `chgrp-dereference-symlink`, `chgrp-R-implies-h`) and `gnu-diff.yaml`'s header
lists what is in and what is out.

## How the walk reaches an entry (not a difference)

Nothing the *walk* found is reached by path, which is the reference's shape: every call it
makes while walking is at-family against the directory `fts` is holding
(`chown-core.c:421-423` `lchownat (fts->fts_cwd_fd, file, …)`, 445-455 `chownat (…)`,
399 `fstatat (…, file, …, 0)`). In `run.rs`, `process`, `walk`, `change_file` and
`change_unstat` carry `at: Option<(&DirHandle, &OsStr)>`:

* the descent: `DirHandle::open_dir_at` (api-0.53), or `open_dir_at_following` when the
  traversal follows links — `-L` at every level, and `-H` only at a command-line operand
  (`chgrp.c:231-240`: `-R` implies `-h` for what it walks; `-H`/`-L` decide descent only);
* the change: `DirHandle::set_owner_at(name, None, Some(gid), follow)` (api-0.56) — the
  `uid` argument is always `None`, chgrp never touches the owner;
* the dereferencing `stat`: `metadata_at(name, true)` on the same handle, and
  `ctx.fs().metadata(p, true)` for a `--reference` RFILE (always dereferenced, GNU's
  `stat` on RFILE at `chgrp.c:117-127`).

`None` is an operand named on the command line, and only that one is reached by path
(`AuthFs::set_owner`, `open_dir`, `metadata`), because that is the one entry
`FTS_COMFOLLOW` follows a link for. The *spelling* in the diagnostics and the `-v`/`-c`
rows is the path built from the operand in both cases, as `ent->fts_path` prints it.

Two errno readings, both measured: a change refused with `EOPNOTSUPP` (95) is
`Change::NotApplied`, not a failure (a filesystem without group ownership — GNU treats
`chown(2)`'s `EINVAL`/`EPERM`-without-message forms the same way), and a walk that meets
`ENOENT` (2) mid-`fts` reports the file as inaccessible without aborting the walk.

## G10 numbers

Card §10 waives G10 ("side-effect only, chown's walk") and asks for one timing in
NOTES.md instead. The gate ran `benches/bench.yaml` anyway (hyperfine, 3 warm-up + 10
measured runs, release static build, corpus `tree-10k`, both sides in the pinned
reference container), and both rows passed the ordinary thresholds — kept here for
information:

| Row | gvnix wall | GNU wall | ratio | gvnix RSS | GNU RSS |
|---|---|---|---|---|---|
| `chgrp-R-tree` (`-R --reference=<a corpus file> tree-10k`) | 37.71 ms | 34.18 ms | ×1.08 (raw ×1.10) | 7396 KiB | 2080 KiB |
| `chgrp-Rv-tree` (`-Rv --reference=<a corpus file> tree-10k`) | 190.61 ms | 225.41 ms | ×0.84 (raw ×0.85) | 7588 KiB | 2212 KiB |

Each row asks for the group of a file of the same corpus copy via `--reference`, so the
request is the container user's own group whatever uid the host runs as: no `chown(2)`
call is made and the rows measure the walk itself. (The rows used to ask for the literal
`1000`, which the CI hosts' user — uid 1001 — is not a member of: `chgrp 1000` answered
`Operation not permitted` and exited 1, GNU and gvnix alike, and hyperfine aborted the run
before it measured anything. The `--reference` form is host-independent and is the
regression fix for that; the applet's own behaviour was correct throughout.) The `-v` row
reports every file, which is where the 190 ms goes — still faster than GNU's report path.
gvnix's RSS is above GNU's but inside the 2×+8 MiB limit: the at-family walk keeps a
`Vec<(u64, u64)>` of ancestor `(dev, ino)` pairs for cycle detection and one `PathBuf` per
walked entry for the display spelling. Not the empty GROUP: `sh_join` in
`xtask/src/tools.rs:458-470` drops an empty-string argument (an xtask bug outside this
applet's tree — the reply notes it).

## Open questions for review

None.
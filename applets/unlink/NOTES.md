# `unlink` notes

## Known differences from GNU

1. **`--help` and `--version` print gvnix's texts, not GNU's** — the house deviation every
   applet makes (as `printenv`, `sleep` and the rest record): `--help` is rendered from
   `command()` (GNU's usage line is two lines, `unlink FILE` / `or:  unlink OPTION`, gvnix
   renders one, `unlink FILE`, and gvnix's option table lists the two long options), and
   `--version` is the `unlink (gvnix 0.1.0)` banner of the other applets, not GNU's
   `unlink (GNU coreutils) 9.4` package lines. What is GNU-recordable is pinned: exit 0,
   nothing on stderr, and the fact that they end option processing
   (golden `unlink-err-help-ends-options`, `unlink-err-version-ends-options`).
2. **The removal is `AuthFs::remove_file(path)`, not a `DirHandle::remove_at`.** The card
   (§1) names `Dir::remove_at(name, false)`; `remove_at` takes one component of a
   directory the applet holds open, and `unlink`'s operand is a whole path GNU resolves
   itself (`unlink a/b/c`, `unlink ..`, `unlink ''`). The template `rm` removes an
   *argument* the same way — `ctx.fs().remove_file(disp)`, its `remove_at`'s `Loc::Arg`
   arm, src/remove.c:391-403 — and the handle form is for entries a walk reaches. The
   call goes through the core either way, so the auth policy sees the removal as
   `ActionClass::Delete` before it happens, which is what the card asks for; the syscall
   is `unlink` on the operand path, exactly GNU's.

## Deliberate deviations (approved by Claude)

None.

## Open questions for review

None.
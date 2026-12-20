# `sum` changelog

## 0.1.0 — unreleased

- Initial implementation. Prints the BSD (16-bit, 1024-byte blocks) or System V
  (512-byte blocks) checksum and block count of each operand, in the order given, one line
  each: `<sum> <blocks> <name>`. `-r` selects BSD (the default), `-s`/`--sysv` selects System
  V, and the last of `-r`/`-s` wins. With no operand, or a `-` operand, the stage input is
  read; a nameless line has no trailing name (and no trailing space). A missing file or a
  directory is reported on stderr (`sum: NAME: <errno>`) and the remaining operands are still
  summed, exit 1.
- The two algorithms are the core's `gvnix_applet_api::checksum::Algo::Bsd`/`Algo::Sysv`
  (api-0.110), the same ones `cksum -a bsd|sysv` uses, so the two commands cannot drift;
  this applet is the arguments, the `AppletMeta`, the schema (`coreutils.sum@1`: `file`,
  `hash`, `algo`, `size`) and GNU's output line.
- Schema: `file` is present only when the command line named operands; `hash`, `algo` and
  `size` are always present. Plan lowering is `opaque`; no pushdown.
# `truncate` changelog

## 0.1.0 — unreleased

Initial implementation: GNU coreutils 9.4's `truncate`, written from the reference and
from uutils/coreutils 0.12.0's `src/uu/truncate` (see UPSTREAM.md for what was reused,
adapted and replaced, and NOTES.md for every measurement).

* Options: `-c`/`--no-create`, `-o`/`--io-blocks`, `-r`/`--reference=RFILE`,
  `-s`/`--size=SIZE`, `--help`, `--version`, with GNU's abbreviation of a long option and
  glibc's five option errors verbatim (`-h` and `-?` are invalid options here as they are
  in the reference).
* The size grammar is the reference's, not uutils': `xstrtoimax`'s numbers with the
  suffixes `truncate.c` passes it, the six mode letters and their arithmetic, the
  reference's four post-loop checks in its order, and its exit statuses — every failure
  is 1, there is no exit-2 path.
* Actions: `truncate.write` (one `Path` per operand, `size` attribute holding the mode
  letter and the expanded units, e.g. `<1024` for `-s <1K`) and `truncate.read` for the
  reference. `--help`, `--version` and a size refused in the option loop claim nothing.
* Known difference from GNU: a `-r` reference that is a **directory** is sized by its
  `st_size`, where GNU seeks on the open directory and fails. The measurements, the reason
  (the api has no seek on a read handle) and the request are in NOTES.md and
  docs/04-api-request.md. A FIFO or socket is refused rather than opened, which is what
  GNU's `O_NONBLOCK` open answers for it (`ENXIO`), because a plain open would wait forever.
* Cancellation answers 130 (`Status::cancelled()`) and leaves the operands not yet reached
  alone.
* Per operand the run is a create-open, one `fstat` (only when a relative mode or `-o` needs
  the answer), one `ftruncate`, one `close`; extending is a hole, never written bytes. NOTES.md
  "What `truncate -s 1G` actually costs".

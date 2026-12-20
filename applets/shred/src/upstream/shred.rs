// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: src/uu/shred/src/shred.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 — the
// deletion-method enum, which mirrors GNU's `enum remove_method` (coreutils-9.4
// src/shred.c:112-118) one to one and is reused as is.
//! The pieces of the uutils `shred` implementation that survive this port.
//!
//! The card (§1.1) says to reuse the upstream implementation first, and GNU wins wherever
//! the two disagree. Upstream's *scheduling engine* disagrees with GNU everywhere it can be
//! measured, so it is not ported (playbook §1.1 approach 4, with the evidence in
//! `UPSTREAM.md`):
//!
//! * `create_standard_pass_sequence` / `create_test_compatible_sequence` shuffle a fixed
//!   22-entry pattern table with `rand::StdRng`; GNU builds the sequence with `genpattern`
//!   over its own `patterns[]` table (random-pass blocks plus 1/2/3/4/5/6-bit groups) and
//!   a Bresenham scatter, choosing patterns with gnulib's `randint_choose`. Measured with
//!   `cargo xtask gnu-run`: for `-n 20` with a fixed `--random-source` GNU prints
//!   `random aaaaaa b6db6d 249249 999999 000000 111111 444444 ffffff 888888 random 333333
//!   666666 555555 db6db6 924924 bbbbbb 492492 6db6db random`, upstream's shim prints
//!   `ffffff 924924 888888 db6db6 777777 492492 ...` — different sequences, so GNU wins.
//!   The GNU algorithm is ported afresh in `crate::passes`.
//! * `BytesWriter`/`fill_from_rng` read the random source afresh per pass and never hit
//!   the source's end on small pass counts; GNU's `randread`/`randint` share one buffered
//!   source across all passes (and across all operands), which drains a large source for
//!   `-n >= 6` and then reports `end of file` (measured). Ported afresh in `crate::passes`.
//! * `FilenameIter` obfuscates names differently from GNU's `incname` (a big-endian
//!   base-64 counter over GNU's `nameset`, with `RENAME_NOREPLACE` renames and a parent
//!   directory sync). GNU wins; ported afresh in `crate::passes`.
//! * `split_on_blocks`/`OPTIMAL_IO_BLOCK_SIZE` are upstream's block arithmetic; GNU's
//!   `do_wipefd`/`dopass` size rules (`ST_BLKSIZE` round-up, `i_size`, the `--exact`
//!   meaning) are different and are ported afresh in `crate::run`.
//!
//! What remains here is the enum both implementations share.

// upstream: shred.rs:99-105 (`RemoveMethod`)
/// How `-u`/`--remove` deletes the file after overwriting it. Mirrors GNU's
/// `enum remove_method` (coreutils-9.4 src/shred.c:112): `None` is GNU's `remove_none`
/// (no `-u`), the rest are `remove_unlink`, `remove_wipe` and `remove_wipesync`.
// gvnix: `Debug`, `Default` and `Eq` for the args struct and the argmatch replay
// (`AppletImpl::Args` must be `Clone`); GNU's default is `remove_none`
// (src/shred.c:1166, `struct Options flags = { 0, }`).
#[derive(PartialEq, Clone, Copy, Debug, Default, Eq)]
pub enum RemoveMethod {
    /// Default method: only obfuscate the file data.
    #[default]
    None,
    /// The same as `None` + unlink the file.
    Unlink,
    /// The same as `Unlink` + obfuscate the file name before unlink.
    Wipe,
    /// The same as `Wipe` + sync the file name changes.
    WipeSync,
}

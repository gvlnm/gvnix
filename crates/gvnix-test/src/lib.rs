// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
// upstream: tests/uutests/src/lib/lib.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69

//! `gvnix-test`: the uutils `uutests` harness, adapted for gvnix (03 C0.12).
//!
//! Port an upstream test by changing `uutests::` to `gvnix_test::` in its imports. The
//! command under test is `gvnix <applet>`; the binary is `$GVNIX_TEST_BIN`, or the `gvnix`
//! binary of the current Cargo profile. Fixtures come from `tests/fixtures/<applet>/`.
//!
//! Upstream copyright: see `vendor/uutils-coreutils/LICENSE` (MIT).
#![allow(clippy::all, clippy::pedantic, unused_imports, dead_code)]

#[macro_use]
pub mod macros;
pub mod random;
pub mod util;

/// Re-exported so ported upstream tests need only an import change.
#[cfg(unix)]
pub use rlimit;

/// Re-exported so ported upstream tests can name `nix` signals (`kill_with_custom_signal`).
#[cfg(unix)]
pub use nix;

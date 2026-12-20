// upstream: vendor/uutils-coreutils/src/uu/hostid/src/hostid.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// What is reused is `uumain`'s tail: mask the identifier to 32 bits and print it as eight
// lower-case hexadecimal digits plus a newline (`{result:0>8x}`). Its *sources* are not
// copied: upstream's `gethostid()` reads `/etc/hostid` and resolves the host name itself,
// and 04 §7 keeps the file read and the name resolution out of an applet — the core computes
// glibc's `gethostid` and [`RunCtx::host_id`] (api-0.122) hands over the number, already a
// `u32`, so upstream's `result &= 0xffff_ffff` mask (there for a `c_long` whose upper bits
// are unspecified) has nothing left to mask here.

//! The identifier's hex form, adapted from upstream `hostid` (see `applets/hostid/UPSTREAM.md`).
//!
//! upstream: `vendor/uutils-coreutils/src/uu/hostid/src/hostid.rs`@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//! (`uumain`'s tail). Two deliberate changes, each recorded in `UPSTREAM.md`:
//!
//! - the number comes from [`RunCtx::host_id`] (api-0.122) instead of upstream's own
//!   `gethostid()`, which 04 §7 forbids an applet from computing (it opens `/etc/hostid` and
//!   resolves the host name); the core's value is already 32 bits wide, so the mask is gone;
//! - the write goes through `StageIo` in [`crate::run`], so a closed downstream is
//!   `Flow::Stop` rather than an error (04 §4), and `--help`/`--version` print from there
//!   because glibc does it inside the option loop and exits.

use gvnix_applet_api::prelude::*;

/// What `hostid` prints: the host's identifier from the core, as eight lower-case
/// hexadecimal digits (spec card §7 pitfall 1). The error is the core's own (`gethostid`
/// elsewhere than Linux, or a malformed `GVNIX_TEST_HOSTID`), rendered as `hostid: <message>`
/// with exit 1 (04 §4, spec card §6).
pub fn line(ctx: &RunCtx) -> Result<String, RunError> {
    let id = ctx.host_id()?;
    Ok(format!("{id:08x}"))
}

#[cfg(test)]
mod tests {
    /// The format itself, against the values the spec card §7 pitfall 1 measured: 10.0.2.100
    /// is `000a6402`, 127.0.1.1 is `007f0101`, and no identifier is `00000000`.
    #[test]
    fn eight_lower_case_hex_digits() {
        assert_eq!(format!("{:08x}", 0x000a_6402u32), "000a6402");
        assert_eq!(format!("{:08x}", 0x007f_0101u32), "007f0101");
        assert_eq!(format!("{:08x}", 0u32), "00000000");
        assert_eq!(format!("{:08x}", u32::MAX), "ffffffff");
    }
}

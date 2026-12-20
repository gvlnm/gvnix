//! macOS's login records (preview, owner 2026-12-12; utmp.rs reads them): `/var/run/utmpx`,
//! `struct utmpx` of 628 bytes: `ut_user[256]` at 0, `ut_id[4]` 256, `ut_line[32]` 260,
//! `ut_pid` 292, `ut_type` (short) 296. Measured on a Mac (macOS 27.0.1): 17 records,
//! 8 USER_PROCESS with a name, as `who`. The BSDs are not measured yet.

pub const RECORD: usize = 628;
pub(crate) const TYPE_AT: usize = 296;
pub(crate) const USER_AT: usize = 0;
pub(crate) const UTMP: &str = "/var/run/utmpx";

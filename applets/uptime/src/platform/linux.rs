//! Linux's login records (utmp.rs reads them).

/// One Linux `struct utmp` record, in bytes.
pub const RECORD: usize = 384;
/// `ut_type`'s offset in the record (`short`).
pub(crate) const TYPE_AT: usize = 0;
/// `ut_user[32]`'s offset in the record (`ut_line[32]` at 8, `ut_id[4]` at 40).
pub(crate) const USER_AT: usize = 44;
/// Where the records are.
pub(crate) const UTMP: &str = "/run/utmp";

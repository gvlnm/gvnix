//! No utmp here: Linux's layout, at a path that does not exist (0 users).

pub const RECORD: usize = 384;
pub(crate) const TYPE_AT: usize = 0;
pub(crate) const USER_AT: usize = 44;
pub(crate) const UTMP: &str = "/run/utmp";

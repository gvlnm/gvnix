//! The same name and number as `linux.rs`. `id` is UNIX-only (spec card §6); G1 only
//! asks that this compiles, and `errno.h` numbers `ERANGE` as glibc does.

/// `ERANGE`.
pub const ERANGE: i32 = 34;

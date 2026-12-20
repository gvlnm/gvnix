//! The same names and numbers as `linux.rs`, for the other Unix systems (macOS, BSD):
//! their `errno.h` numbers `ERANGE` the same way, and this is the message GNU prints.

/// `ERANGE`: a numeric USER operand that does not fit `unsigned long`.
pub const ERANGE: i32 = 34;

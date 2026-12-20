//! The `errno` the reference's messages name for Linux (`asm-generic/errno.h`). The
//! `id` applet needs one: `id USER` with digits too wide for `unsigned long` answers
//! `no such user: Numerical result out of range`, because `strtoul` sets `ERANGE` and
//! GNU prints `errno` with its message (`lib/xstrtol.c:113-118`, `src/id.c:248`).

/// `ERANGE`: a numeric USER operand that does not fit `unsigned long`.
pub const ERANGE: i32 = 34;

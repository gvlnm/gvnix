// No platform policy for `arch` (spec card §6): the machine name comes from the
// core's `ctx.uname()` on every platform. The file exists because 04 §6 requires the
// five `src/platform/` files even when empty.
pub fn _none() {}

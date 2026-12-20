//! Linux's share of `pkill`: what procps' signal table knows that no portable description
//! of it does (local/signals.c:34-67).

/// The names in procps' table that are another signal's number under a second name. The
/// numbers themselves come from the core's table by the name on the right, so a platform whose
/// table lacks `SIGCHLD` has no `CLD` either.
pub const SIGNAL_ALIASES: &[(&str, &str)] = &[("CLD", "CHLD"), ("IO", "POLL"), ("IOT", "ABRT")];

/// `SIGRTMIN` as Linux defines it, which is the number procps uses both to build the
/// `RTMIN`/`RTMIN+n` names (`signal_number_to_name`, local/signals.c:209-214) and to bound
/// `signal_name_to_number`'s numeric answer (`val + SIGRTMIN > 127`, local/signals.c:184).
pub const RTMIN: Option<i32> = Some(34);

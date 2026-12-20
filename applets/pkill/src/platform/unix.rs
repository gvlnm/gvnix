//! Not Linux: no `SIGNALS`-table aliases, and no real-time block for procps' `RTMIN` naming
//! or its `SIGRTMIN` bound to work on. See `platform/linux.rs` for what these are on Linux.
pub const SIGNAL_ALIASES: &[(&str, &str)] = &[];
pub const RTMIN: Option<i32> = None;

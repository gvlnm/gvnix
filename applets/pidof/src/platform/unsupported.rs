//! The `unsupported` half of the platform split (04 §6): `pidof` needs no system call of its
//! own — the process table, the working directory and the file checks all come from
//! `RunCtx`, so there is nothing OS-specific here.

/// Whether programs go by Windows' names and paths: `\\` too, `.exe`, any case
/// (`matcher::windows_hit`).
pub const WINDOWS_NAMES: bool = false;

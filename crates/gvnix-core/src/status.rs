/// Exit status of an applet or pipeline stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Status(u8);

impl Status {
    pub const OK: Status = Status(0);

    pub const fn code(n: u8) -> Status {
        Status(n)
    }

    /// Exit code 2, where GNU uses it for usage errors.
    pub const fn usage() -> Status {
        Status(2)
    }

    /// 130: stopped by cancellation (SIGINT).
    pub const fn cancelled() -> Status {
        Status(130)
    }

    pub const fn as_u8(self) -> u8 {
        self.0
    }

    pub const fn is_ok(self) -> bool {
        self.0 == 0
    }

    /// 126: refused by the auth policy (produced by the dispatcher, never by applets).
    pub const fn denied() -> Status {
        Status(126)
    }

    /// 127: command not found.
    pub const fn not_found() -> Status {
        Status(127)
    }

    /// 70 (`EX_SOFTWARE`): the stage panicked.
    pub const fn internal() -> Status {
        Status(70)
    }

    /// The worse of two statuses: the non-zero one, or `b` when both are non-zero.
    pub const fn worst(a: Status, b: Status) -> Status {
        if b.0 != 0 { b } else { a }
    }
}

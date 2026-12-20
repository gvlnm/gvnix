use std::fmt;

/// An argument error, reported GNU-style with a "Try '<prog> --help'" line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsageError {
    pub message: String,
    /// The exit status; `None` is the applet's `USAGE_EXIT`.
    pub code: Option<u8>,
    /// Whether the "Try '<prog> --help' for more information." line follows.
    pub hint: bool,
    /// Messages GNU printed before `message` while it kept reading the options
    /// (api-0.81), in order, each without the `<prog>: ` prefix.
    pub earlier: Vec<String>,
    /// GNU printed `message` and kept reading the options (`error (0, 0, …); ok = false;`,
    /// api-0.81): the core may add getopt errors after it. [`UsageError::deferred`].
    pub deferred: bool,
    /// `message` is the whole stderr text, printed as it is: no `<prog>: ` prefix, no
    /// "Try" line (api-0.102: iproute2's `Object "foo" is unknown, try "ip help".`).
    pub raw: bool,
}

impl UsageError {
    pub fn new(message: impl Into<String>) -> UsageError {
        UsageError {
            message: message.into(),
            code: None,
            hint: true,
            earlier: Vec::new(),
            deferred: false,
            raw: false,
        }
    }

    /// A value error GNU reports and then keeps reading the options, failing after its
    /// loop with `usage (EXIT_FAILURE)` (api-0.81; `nl -b x -s`: the style error, then
    /// getopt's `option requires an argument -- 's'`, then the Try line). Collect them in
    /// order and return them as one error with [`UsageError::chain`].
    pub fn deferred(message: impl Into<String>) -> UsageError {
        UsageError {
            deferred: true,
            ..UsageError::new(message)
        }
    }

    /// Several errors of one option loop as one, in the order GNU printed them: the last
    /// is the error (its code, hint and `deferred`), the others are `earlier`. `None` for
    /// no errors.
    pub fn chain(errors: impl IntoIterator<Item = UsageError>) -> Option<UsageError> {
        let mut out: Option<UsageError> = None;
        for e in errors {
            out = Some(match out {
                None => e,
                Some(prev) => {
                    let mut earlier = prev.earlier;
                    earlier.push(prev.message);
                    earlier.extend(e.earlier);
                    UsageError { earlier, ..e }
                }
            });
        }
        out
    }

    /// Every message, in order: `earlier`, then `message`.
    pub fn messages(&self) -> impl Iterator<Item = &str> {
        self.earlier
            .iter()
            .map(String::as_str)
            .chain(std::iter::once(self.message.as_str()))
    }

    /// The same error with another exit status (GNU `ls`: an argmatch failure is
    /// `usage (EXIT_FAILURE)`, 1, where its other usage errors are 2).
    pub fn with_code(mut self, code: u8) -> UsageError {
        self.code = Some(code);
        self
    }

    /// A `die()` during option parsing: `<prog>: <message>` and no "Try" line (GNU `ls -w
    /// x`: `ls: invalid line width: ‘x’`, status 2).
    pub fn fatal(message: impl Into<String>, code: u8) -> UsageError {
        UsageError {
            code: Some(code),
            hint: false,
            ..UsageError::new(message)
        }
    }

    /// A usage error whose stderr text is `text` exactly (it ends with its own newline), with
    /// status `code` (api-0.102). For tools whose messages carry no program name, such as
    /// iproute2's (`Object "foo" is unknown, try "ip help".`, exit 1).
    pub fn raw(text: impl Into<String>, code: u8) -> UsageError {
        UsageError {
            code: Some(code),
            hint: false,
            raw: true,
            ..UsageError::new(text)
        }
    }

    /// An out-of-scope flag of the pilot (08 §2): listed in `--help`, rejected here.
    pub fn unsupported(flag: &str) -> UsageError {
        UsageError::new(format!("option '{flag}' is not supported by gvnix yet"))
    }
}

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UsageError {}

/// A plan-time error from `describe()` (unknown field, type mismatch, …).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanError {
    pub message: String,
}

impl PlanError {
    pub fn new(message: impl Into<String>) -> PlanError {
        PlanError {
            message: message.into(),
        }
    }
}

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for PlanError {}

/// A fatal run-time error (per-file errors are soft errors, not `RunError`s).
#[derive(Debug)]
pub enum RunError {
    Io(std::io::Error),
    Unsupported {
        feature: String,
        os: &'static str,
    },
    /// Refused by the policy (exit 126).
    Denied(String),
    Other(String),
}

impl RunError {
    pub fn unsupported(feature: impl Into<String>, os: &'static str) -> RunError {
        RunError::Unsupported {
            feature: feature.into(),
            os,
        }
    }
}

impl From<std::io::Error> for RunError {
    fn from(e: std::io::Error) -> Self {
        RunError::Io(e)
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Io(e) => f.write_str(&gvnix_sys::error_text(e)),
            RunError::Unsupported { feature, os } => {
                write!(f, "{feature} is not supported on {os}")
            }
            RunError::Denied(m) | RunError::Other(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for RunError {}

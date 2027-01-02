//! `--port in=URI`, once or several times (02 §7.1): where a stage's input comes from.
//!
//! All inputs are opened before the command starts, so that one that is not there is told before
//! anything is written. They are read one after the other. A command that reads text gets them
//! joined ([`Joined`]); records are decoded by input, each with its own fields
//! ([`crate::decode`]).

use gvnix_ports::{NatsTarget, S3Target, Unpacking};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub(crate) enum From {
    S3(Box<S3Target>),
    File(PathBuf),
    Nats(Box<NatsTarget>),
}

/// One `--port in=URI`.
#[derive(Clone, Debug)]
pub(crate) struct InPort {
    pub from: From,
    pub how: Unpacking,
    /// `on_error=skip`: the others are read when this one fails.
    pub skip: bool,
}

impl InPort {
    /// As messages and the column `source` have it: no parameters, no credential.
    pub fn name(&self) -> String {
        match &self.from {
            From::S3(t) => t.uri(),
            From::File(p) => gvnix_applet_api::quote_path(p),
            From::Nats(t) => t.uri(),
        }
    }

    /// A subscription with no `max=`, `idle=` or `for=` never ends (02 §13.2).
    pub fn unbounded(&self) -> bool {
        matches!(&self.from, From::Nats(t) if !t.bounded())
    }

    pub fn open(&self, st: &crate::s3::Stage<'_>) -> Result<Box<dyn Read + Send>, String> {
        let r = match &self.from {
            From::S3(t) => crate::s3::reader(st, t)?,
            From::Nats(t) => return crate::nats::reader(st, t),
            From::File(p) => {
                let abs = gvnix_sys::absolutize(st.cwd, p);
                st.authz.check_path(&abs, gvnix_core::ActionClass::Read)?;
                let told = |e: &io::Error| format!("{}: {}", self.name(), gvnix_sys::error_text(e));
                let f = std::fs::File::open(&abs).map_err(|e| told(&e))?;
                if f.metadata().is_ok_and(|m| m.is_dir()) {
                    return Err(told(&io::ErrorKind::IsADirectory.into()));
                }
                Box::new(f)
            }
        };
        Ok(match self.how {
            Unpacking::None => r,
            how => Box::new(gvnix_compress::stream::Unpacked::new(how, r)),
        })
    }
}

/// An input that is open.
pub struct Source {
    pub name: String,
    pub skip: bool,
    pub r: Box<dyn Read + Send>,
}

/// What `on_error=skip` has passed over: told at the end of the stage, whose status is then not 0
/// although its output counts.
#[derive(Clone, Debug, Default)]
pub struct Skipped(Arc<Mutex<Vec<String>>>);

impl Skipped {
    pub fn add(&self, m: String) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(m);
    }
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

/// `NAME: MESSAGE`, unless the message has the name already.
pub fn named(name: &str, m: &str) -> String {
    if m.contains(name) {
        m.to_string()
    } else {
        format!("{name}: {m}")
    }
}

/// Inputs as one text: a last line without its newline is not joined to the next input's first.
pub(crate) struct Joined {
    sources: std::iter::Peekable<std::vec::IntoIter<Source>>,
    /// The last byte was no newline.
    open_line: bool,
    got: bool,
    skipped: Skipped,
}

impl Joined {
    pub fn new(sources: Vec<Source>, skipped: Skipped) -> Joined {
        Joined {
            sources: sources.into_iter().peekable(),
            open_line: false,
            got: false,
            skipped,
        }
    }
}

impl Read for Joined {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if b.is_empty() {
            return Ok(0);
        }
        while let Some(s) = self.sources.peek_mut() {
            if self.open_line && !self.got {
                (b[0], self.open_line) = (b'\n', false);
                return Ok(1);
            }
            match s.r.read(b) {
                Ok(0) => {}
                Ok(n) => {
                    self.got = true;
                    self.open_line = b[n - 1] != b'\n';
                    return Ok(n);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => return Err(e),
                Err(e) => {
                    let m = named(&s.name, &gvnix_sys::error_text(&e));
                    if !s.skip {
                        self.sources = Vec::new().into_iter().peekable();
                        return Err(io::Error::new(e.kind(), m));
                    }
                    self.skipped.add(format!("{m} (the rest of it is skipped)"));
                }
            }
            self.sources.next();
            self.got = false;
        }
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Cut(&'static [u8]);
    impl Read for Cut {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            match self.0.read(b)? {
                0 => Err(io::Error::other("gone")),
                n => Ok(n),
            }
        }
    }
    fn src(name: &str, skip: bool, r: impl Read + Send + 'static) -> Source {
        Source {
            name: name.into(),
            skip,
            r: Box::new(r),
        }
    }

    #[test]
    fn lines_of_two_inputs_stay_apart() {
        let all = |v: &[&'static str]| {
            let s = v.iter().map(|t| src("x", false, t.as_bytes())).collect();
            let mut t = String::new();
            Joined::new(s, Skipped::default())
                .read_to_string(&mut t)
                .unwrap();
            t
        };
        assert_eq!(all(&["a\nb", "c\n", "d"]), "a\nb\nc\nd");
        assert_eq!(all(&["a\n", "", "b\n"]), "a\nb\n");
        assert_eq!(all(&["", ""]), "");
        assert_eq!(all(&["a"]), "a");
    }

    #[test]
    fn a_failed_input_stops_or_is_skipped() {
        for skip in [false, true] {
            let sk = Skipped::default();
            let s = vec![src("bad", skip, Cut(b"a")), src("good", false, &b"b\n"[..])];
            let mut t = String::new();
            let r = Joined::new(s, sk.clone()).read_to_string(&mut t);
            if skip {
                r.unwrap();
                assert_eq!(t, "a\nb\n");
                assert_eq!(sk.take(), ["bad: gone (the rest of it is skipped)"]);
            } else {
                assert_eq!(r.unwrap_err().to_string(), "bad: gone");
                assert!(sk.take().is_empty());
            }
        }
    }
}

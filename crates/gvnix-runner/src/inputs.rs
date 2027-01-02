//! `--port in=URI`, once or several times (02 §7.1): where a stage's input comes from.
//!
//! All inputs are opened before the command starts, so that one that is not there is told before
//! anything is written. They are read one after the other. A command that reads text gets them
//! joined ([`Joined`]); records are decoded by input, each with its own fields
//! ([`crate::decode`]).

use gvnix_ports::{NatsTarget, S3Target, Unpacking};
use std::collections::VecDeque;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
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
    /// `order=any`
    pub any: bool,
    /// `parallel=N`
    pub parallel: Option<usize>,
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

    /// `only`: an archive is refused.
    pub fn open(
        &self,
        st: &crate::s3::Stage<'_>,
        only: Option<Only>,
    ) -> Result<Box<dyn Read + Send>, String> {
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
        let r = match self.how {
            Unpacking::None => r,
            how => Box::new(gvnix_compress::stream::Unpacked::new(how, r)),
        };
        Ok(match only {
            Some(only) => Box::new(NoArchive {
                r,
                only,
                head: Some(Vec::new()),
                at: 0,
            }),
            None => r,
        })
    }
}

/// What an input has to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Only {
    /// One of several: one stream each.
    Streams,
    /// Records are decoded from it.
    Records,
}

/// The first bytes that tell a tar archive.
const TAR_LOOK: usize = 262;

/// `tar` or `zip`, by the first bytes.
fn archive(b: &[u8]) -> Option<&'static str> {
    if b.get(257..TAR_LOOK) == Some(b"ustar") {
        Some("tar")
    } else if b.starts_with(b"PK\x03\x04") || b.starts_with(b"PK\x05\x06") {
        Some("zip")
    } else {
        None
    }
}

/// An input that is not an archive (after unpacking: `x.tar.gz` is one).
struct NoArchive {
    r: Box<dyn Read + Send>,
    only: Only,
    /// Until it is known. Then what is left of it goes out first.
    head: Option<Vec<u8>>,
    at: usize,
}

impl Read for NoArchive {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let Some(head) = &mut self.head else {
            return self.r.read(b);
        };
        if self.at == 0 {
            // Text has no NUL, and the name in a tar header ends with one: a log that grows
            // slowly does not wait here.
            while head.len() < 4 || (head.len() < TAR_LOOK && head.contains(&0)) {
                let mut more = [0; TAR_LOOK];
                let n = self.r.read(&mut more[..TAR_LOOK - head.len()])?;
                if n == 0 {
                    break;
                }
                head.extend_from_slice(&more[..n]);
            }
            if let Some(kind) = archive(head) {
                let how = match (self.only, kind) {
                    (Only::Streams, _) => "several inputs are for plain or packed streams",
                    (_, "tar") => "unpack it first: gvnix tar -xO --port in=… | gvnix from FORMAT",
                    _ => "unpack it first",
                };
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("a {kind} archive; {how}"),
                ));
            }
        }
        let n = b.len().min(head.len() - self.at);
        b[..n].copy_from_slice(&head[self.at..self.at + n]);
        self.at += n;
        if self.at == head.len() {
            self.head = None;
            if n == 0 {
                return self.r.read(b);
            }
        }
        Ok(n)
    }
}

/// An input that is open.
pub struct Source {
    pub name: String,
    pub skip: bool,
    pub r: Box<dyn Read + Send>,
}

/// How several inputs are read.
#[derive(Clone, Copy, Debug)]
pub struct Together {
    /// Inputs at the same time.
    pub at_once: usize,
    /// What comes first goes first, whichever input it is from.
    pub any: bool,
}

impl Together {
    /// One `order=any` or `parallel=N` is for the whole command; the largest N counts.
    pub(crate) fn of(ports: &[InPort]) -> Together {
        Together {
            at_once: ports.iter().filter_map(|p| p.parallel).max().unwrap_or(4),
            any: ports.iter().any(|p| p.any),
        }
    }
}

/// Pieces of one input that wait for their turn. With it the memory has a limit.
const WAITING: usize = 8;

/// Results of work on several inputs, in the order of the inputs or as they come.
pub(crate) struct Results<R> {
    /// One for each input, or one for all.
    from: std::vec::IntoIter<Receiver<R>>,
    now: Option<Receiver<R>>,
    died: Arc<AtomicBool>,
}

/// Tells that a thread has panicked: its input only seems to have ended.
struct Alive(Arc<AtomicBool>);

impl Drop for Alive {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.0.store(true, Ordering::Relaxed);
        }
    }
}

impl<R> Iterator for Results<R> {
    type Item = R;
    fn next(&mut self) -> Option<R> {
        loop {
            match self.now.as_ref()?.recv() {
                Ok(r) => return Some(r),
                Err(_) => {
                    // that input has ended, or this stage ends as its thread did
                    assert!(
                        !self.died.load(Ordering::Relaxed),
                        "reading an input panicked"
                    );
                    self.now = self.from.next();
                }
            }
        }
    }
}

/// Does `work` on each item in threads of its own, `t.at_once` at a time, the first items first.
/// When nobody takes the results any more, sending fails and the work has to end. Nobody waits
/// for the threads then: one may be inside a request.
pub(crate) fn spread<T: Send + 'static, R: Send + 'static>(
    items: Vec<T>,
    t: Together,
    work: impl Fn(T, &SyncSender<R>) + Send + Sync + 'static,
) -> io::Result<Results<R>> {
    let n = items.len();
    let (mut to, mut from) = (Vec::new(), Vec::new());
    for _ in 0..if t.any { 1 } else { n } {
        let (a, b) = sync_channel(WAITING);
        to.push(a);
        from.push(b);
    }
    if t.any {
        to = vec![to.remove(0); n];
    }
    let todo: VecDeque<(T, SyncSender<R>)> = items.into_iter().zip(to).collect();
    let todo = Arc::new(Mutex::new(todo));
    let work = Arc::new(work);
    let died = Arc::new(AtomicBool::new(false));
    for _ in 0..t.at_once.clamp(1, n.max(1)) {
        let (todo, work, died) = (todo.clone(), work.clone(), died.clone());
        std::thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                loop {
                    let next = todo.lock().unwrap_or_else(|e| e.into_inner()).pop_front();
                    let Some((item, to)) = next else {
                        return;
                    };
                    // gone before `to`, so the flag is there when the results end
                    let _alive = Alive(died.clone());
                    work(item, &to);
                }
            })?;
    }
    let mut from = from.into_iter();
    let now = from.next();
    Ok(Results { from, now, died })
}

/// The bytes of an input, read ahead by a thread.
struct Ahead {
    from: Receiver<io::Result<Vec<u8>>>,
    died: Arc<AtomicBool>,
    piece: Vec<u8>,
    at: usize,
}

impl Read for Ahead {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.at == self.piece.len() {
            match self.from.recv() {
                Ok(p) => (self.piece, self.at) = (p?, 0),
                Err(_) if self.died.load(Ordering::Relaxed) => {
                    return Err(io::Error::other("reading it stopped"));
                }
                Err(_) => return Ok(0),
            }
        }
        let n = b.len().min(self.piece.len() - self.at);
        b[..n].copy_from_slice(&self.piece[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

const PIECE: usize = 128 * 1024;

/// The same inputs, read and unpacked at the same time.
pub(crate) fn read_ahead(sources: Vec<Source>, t: Together) -> io::Result<Vec<Source>> {
    let mut named = Vec::new();
    let mut inputs = Vec::new();
    for s in sources {
        named.push((s.name, s.skip));
        inputs.push(s.r);
    }
    let t = Together { any: false, ..t };
    let r = spread(inputs, t, |mut r, to: &SyncSender<io::Result<Vec<u8>>>| {
        loop {
            let mut b = vec![0; PIECE];
            let p = match r.read(&mut b) {
                Ok(0) => return,
                Ok(n) => {
                    b.truncate(n);
                    Ok(b)
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            let last = p.is_err();
            if to.send(p).is_err() || last {
                return;
            }
        }
    })?;
    let died = r.died;
    let all = r.now.into_iter().chain(r.from);
    Ok(named
        .into_iter()
        .zip(all)
        .map(|((name, skip), from)| Source {
            name,
            skip,
            r: Box::new(Ahead {
                from,
                died: died.clone(),
                piece: Vec::new(),
                at: 0,
            }),
        })
        .collect())
}

/// What `on_error=skip` has passed over: told at the end of the stage, whose status is then not 0
/// although its output counts.
#[derive(Clone, Debug, Default)]
pub struct Skipped(Arc<Mutex<Vec<String>>>, Arc<AtomicBool>);

impl Skipped {
    /// `broken`: the flag that the stages of the pipeline share (`StageIo::share_broken`).
    pub fn new(broken: Arc<AtomicBool>) -> Skipped {
        Skipped(Arc::default(), broken)
    }
    pub fn add(&self, m: String) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).push(m);
    }
    /// An input failed that was not to be passed over: the output is not complete.
    pub fn broke(&self) {
        self.1.store(true, Ordering::Relaxed);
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
                        self.skipped.broke();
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
    fn inputs_at_the_same_time_keep_their_order() {
        let text = |i: usize| format!("{i}\n").repeat(60_000);
        for at_once in [1, 3, 64] {
            let t = Together {
                at_once,
                any: false,
            };
            let s = (0..9)
                .map(|i| src("x", false, io::Cursor::new(text(i).into_bytes())))
                .collect();
            let mut all = String::new();
            Joined::new(read_ahead(s, t).unwrap(), Skipped::default())
                .read_to_string(&mut all)
                .unwrap();
            assert!(all == (0..9).map(text).collect::<String>(), "{at_once}");
        }
    }

    #[test]
    fn a_thread_that_died_is_not_the_end_of_an_input() {
        struct Dies;
        impl Read for Dies {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                panic!("on purpose")
            }
        }
        let t = Together {
            at_once: 2,
            any: false,
        };
        let s = vec![src("good", false, &b"a\n"[..]), src("bad", false, Dies)];
        let r = Joined::new(read_ahead(s, t).unwrap(), Skipped::default())
            .read_to_string(&mut String::new());
        assert_eq!(r.unwrap_err().to_string(), "bad: reading it stopped");
        for any in [false, true] {
            let t = Together { at_once: 2, any };
            let r = std::panic::catch_unwind(|| {
                spread(vec![1, 2], t, |i, to: &SyncSender<i32>| {
                    let _ = to.send(i);
                    assert!(i == 1, "on purpose");
                })
                .unwrap()
                .count()
            });
            assert!(r.is_err());
        }
    }

    #[test]
    fn work_ends_when_nobody_takes_the_results() {
        for any in [false, true] {
            let left = Arc::new(());
            let l = left.clone();
            let t = Together { at_once: 2, any };
            let mut r = spread(vec![1, 2, 3], t, move |i, to| {
                let _l = &l;
                while to.send(i).is_ok() {}
            })
            .unwrap();
            assert!(r.next().is_some());
            drop(r);
            let end = std::time::Instant::now() + std::time::Duration::from_secs(20);
            while Arc::strong_count(&left) > 1 {
                assert!(std::time::Instant::now() < end, "the threads go on");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }

    #[test]
    fn archives_are_known_by_their_first_bytes() {
        struct One(io::Cursor<Vec<u8>>);
        impl Read for One {
            fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
                self.0.read(&mut b[..1])
            }
        }
        let read = |d: &[u8]| {
            let mut v = Vec::new();
            NoArchive {
                r: Box::new(One(io::Cursor::new(d.to_vec()))),
                only: Only::Streams,
                head: Some(Vec::new()),
                at: 0,
            }
            .read_to_end(&mut v)
            .map(|_| v)
        };
        let mut tar = vec![0; 1024];
        tar[0] = b'f';
        for d in [
            &b""[..],
            b"a",
            b"abc",
            b"PK\n",
            b"{\"a\":1}\n",
            b"\0\0\0\0\0",
            &tar,
        ] {
            assert_eq!(read(d).unwrap(), d);
        }
        tar[257..262].copy_from_slice(b"ustar");
        assert!(
            read(&tar)
                .unwrap_err()
                .to_string()
                .starts_with("a tar archive")
        );
        assert!(
            read(b"PK\x03\x04...")
                .unwrap_err()
                .to_string()
                .starts_with("a zip archive")
        );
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

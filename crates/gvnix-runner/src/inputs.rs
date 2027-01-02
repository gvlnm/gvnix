//! `--port in=URI`, once or several times (02 §7.1): where a stage's input comes from.
//!
//! All inputs are opened before the command starts, so that one that is not there is told before
//! anything is written. They are read one after the other. A command that reads text gets them
//! joined ([`Joined`]); records are decoded by input, each with its own fields
//! ([`crate::decode`]).

use crate::reshape::Reshape;
use crate::schema_file::Choice;
use gvnix_ports::{HttpTarget, NatsTarget, S3Target, Unpacking};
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
    Http(Box<HttpTarget>),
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
    /// The schemas its inputs choose from; empty: the first records decide.
    pub schemas: Arc<Vec<Choice>>,
    /// `select:` for those whose schema brings none.
    pub select: Option<Arc<Reshape>>,
}

impl InPort {
    /// As messages have it: no parameters, no credential.
    pub fn name(&self) -> String {
        match &self.from {
            From::S3(t) => t.uri(),
            From::File(p) => gvnix_applet_api::quote_path(p),
            From::Nats(t) => t.uri(),
            From::Http(t) => t.uri(),
        }
    }

    /// As the column `source` has it.
    fn plain(&self) -> String {
        match &self.from {
            From::File(p) => p.to_string_lossy().into_owned(), // lint: allow(lossy) a column of text
            _ => self.name(),
        }
    }

    /// What the patterns of `schemas:` are held against: the key or path.
    fn key(&self) -> String {
        match &self.from {
            From::S3(t) => t.key.clone(),
            From::Http(t) => t.url.target.split('?').next().unwrap_or("").to_string(),
            _ => self.plain(),
        }
    }

    /// Its records are not taken as they come: the decoder has to know each input.
    pub fn has_own_fields(&self) -> bool {
        !self.schemas.is_empty() || self.select.is_some()
    }

    /// A subscription with no `max=`, `idle=` or `for=` never ends (02 §13.2).
    pub fn unbounded(&self) -> bool {
        matches!(&self.from, From::Nats(t) if !t.bounded())
    }

    /// Whether it stands for all that fit.
    pub fn is_pattern(&self) -> bool {
        match &self.from {
            From::S3(t) => t.key.contains('*'),
            From::File(p) => p.as_os_str().as_encoded_bytes().contains(&b'*'),
            From::Nats(_) | From::Http(_) => false,
        }
    }
}

/// How an input is opened, and opened again.
pub type Open = Arc<dyn Fn() -> io::Result<Box<dyn Read + Send>> + Send + Sync>;

/// With more inputs than this, each is opened when it is its turn: not all stay open.
pub const ALL_OPEN: usize = 16;

/// The most inputs that `*` may stand for.
const MOST: usize = 100_000;

/// One input behind a port, before it is opened.
struct Found {
    from: From,
    how: Unpacking,
    skip: bool,
    client: Option<gvnix_s3::Client>,
    schemas: Arc<Vec<Choice>>,
    select: Option<Arc<Reshape>>,
}

/// Finds what the `*` of a port stands for, in the order of the names.
fn found(p: &InPort, st: &crate::s3::Stage<'_>) -> Result<Vec<Found>, String> {
    let one = |from: From, client: Option<gvnix_s3::Client>| Found {
        from,
        how: p.how,
        skip: p.skip,
        client,
        schemas: p.schemas.clone(),
        select: p.select.clone(),
    };
    let too_many = || format!("{}: more than {MOST} fit", p.name());
    let all = match &p.from {
        From::S3(t) => {
            let client = crate::s3::client(st, t)?;
            if !p.is_pattern() {
                return Ok(vec![one(p.from.clone(), Some(client))]);
            }
            let prefix = t.key.split('*').next().unwrap_or("");
            let mut keys = Vec::new();
            client
                .list(&t.bucket, prefix, &mut |o| {
                    if fits(t.key.as_bytes(), o.key.as_bytes()) && !o.key.ends_with('/') {
                        keys.push(o.key);
                    }
                    keys.len() <= MOST && !st.cancel.load(Ordering::Relaxed)
                })
                .map_err(|e| e.to_string())?;
            if keys.len() > MOST {
                return Err(too_many());
            }
            let mut v = Vec::new();
            for key in keys {
                let mut t = t.clone();
                t.key = key;
                st.authz.check_object(st.name, "s3.get", &t.uri())?;
                v.push(one(From::S3(t), Some(client.clone())));
            }
            v
        }
        From::File(f) if p.is_pattern() && !gvnix_sys::absolutize(st.cwd, f).exists() => {
            let v = files(st, f)?;
            if v.len() > MOST {
                return Err(too_many());
            }
            v.into_iter().map(|f| one(From::File(f), None)).collect()
        }
        _ => return Ok(vec![one(p.from.clone(), None)]),
    };
    if all.is_empty() {
        return Err(format!("{}: nothing fits", p.name()));
    }
    Ok(all)
}

/// Whether `name` fits `pattern`: `*` is any text without a `/`, `**` any text.
pub(crate) fn fits(pattern: &[u8], name: &[u8]) -> bool {
    // the places in `name` that the pattern can have reached so far
    let mut at = vec![false; name.len() + 1];
    at[0] = true;
    let mut i = 0;
    while i < pattern.len() {
        if pattern[i] == b'*' {
            let deep = pattern.get(i + 1) == Some(&b'*');
            for j in 1..=name.len() {
                at[j] |= at[j - 1] && (deep || name[j - 1] != b'/');
            }
            i += 1 + usize::from(deep);
        } else {
            for j in (1..=name.len()).rev() {
                at[j] = at[j - 1] && name[j - 1] == pattern[i];
            }
            at[0] = false;
            i += 1;
        }
    }
    at[name.len()]
}

/// The files that fit a path with `*`, as a shell finds them: no hidden ones.
fn files(st: &crate::s3::Stage<'_>, pattern: &std::path::Path) -> Result<Vec<PathBuf>, String> {
    let mut all = vec![PathBuf::new()];
    for part in pattern.components() {
        let text = part.as_os_str().as_encoded_bytes();
        if !text.contains(&b'*') {
            all.iter_mut().for_each(|p| p.push(part));
            continue;
        }
        if text == b"**" {
            return Err(format!(
                "{}: ** is for keys in S3 only",
                gvnix_applet_api::quote_path(pattern)
            ));
        }
        let mut next = Vec::new();
        for dir in all {
            let abs = gvnix_sys::absolutize(st.cwd, &dir);
            st.authz.check_path(&abs, gvnix_core::ActionClass::Read)?;
            let Ok(list) = std::fs::read_dir(&abs) else {
                continue; // not a folder, or not ours: nothing fits there
            };
            for e in list {
                let e = e.map_err(|e| gvnix_sys::error_text(&e))?;
                let n = e.file_name();
                let n8 = n.as_encoded_bytes();
                if fits(text, n8) && (n8.first() != Some(&b'.') || text.first() == Some(&b'.')) {
                    next.push(dir.join(&n));
                }
            }
        }
        next.sort_unstable();
        all = next;
    }
    all.retain(|p| {
        let m = std::fs::metadata(gvnix_sys::absolutize(st.cwd, p));
        m.is_ok_and(|m| !m.is_dir())
    });
    Ok(all)
}

impl Found {
    fn port(&self) -> InPort {
        InPort {
            from: self.from.clone(),
            how: self.how,
            skip: false,
            any: false,
            parallel: None,
            schemas: self.schemas.clone(),
            select: self.select.clone(),
        }
    }

    /// `only`: an archive is refused.
    fn opener(&self, st: &crate::s3::Stage<'_>, only: Option<Only>) -> Result<Open, String> {
        let raw: Open = match (&self.from, &self.client) {
            (From::S3(t), Some(c)) => {
                let (c, bucket, key) = (c.clone(), t.bucket.clone(), t.key.clone());
                Arc::new(move || crate::s3::open(&c, &bucket, &key))
            }
            (From::File(p), _) => {
                let abs = gvnix_sys::absolutize(st.cwd, p);
                st.authz.check_path(&abs, gvnix_core::ActionClass::Read)?;
                let name = self.port().name();
                Arc::new(move || {
                    let told = |e: &io::Error| {
                        io::Error::new(e.kind(), format!("{name}: {}", gvnix_sys::error_text(e)))
                    };
                    let f = std::fs::File::open(&abs).map_err(|e| told(&e))?;
                    if f.metadata().is_ok_and(|m| m.is_dir()) {
                        return Err(told(&io::ErrorKind::IsADirectory.into()));
                    }
                    Ok(Box::new(f))
                })
            }
            (From::Http(t), _) => crate::web::opener(st, t)?,
            _ => return Err(format!("{}: cannot be opened", self.port().name())),
        };
        let how = self.how;
        Ok(Arc::new(move || {
            let r = raw()?;
            let r = match how {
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
        }))
    }
}

/// Opens when it is first read.
struct Late {
    open: Open,
    r: Option<Box<dyn Read + Send>>,
}

impl Read for Late {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.r.is_none() {
            self.r = Some((self.open)()?);
        }
        match &mut self.r {
            Some(r) => r.read(b),
            None => Ok(0),
        }
    }
}

/// Finds and opens the inputs of a stage. One that is not there is an error before anything is
/// read, or is skipped.
pub(crate) fn open_all(
    ports: &[InPort],
    st: &crate::s3::Stage<'_>,
    only: Option<Only>,
    skipped: &Skipped,
) -> Result<Vec<Source>, String> {
    if let [
        p @ InPort {
            from: From::Nats(t),
            ..
        },
    ] = ports
    {
        return Ok(vec![Source {
            name: p.name(),
            plain: p.plain(),
            skip: false,
            r: crate::nats::reader(st, t)?,
            open: None,
            key: String::new(),
            schemas: Arc::default(),
            select: None,
        }]);
    }
    let mut all = Vec::new();
    for p in ports {
        match found(p, st) {
            Ok(v) => all.extend(v),
            Err(m) if p.skip => skipped.add(format!("{} (skipped)", named(&p.name(), &m))),
            Err(m) => return Err(m),
        }
    }
    let now = all.len() <= ALL_OPEN;
    let mut v = Vec::new();
    for f in &all {
        let (name, plain) = (f.port().name(), f.port().plain());
        let r = f.opener(st, only).and_then(|open| {
            let r = match now {
                true => open().map_err(|e| e.to_string())?,
                false => Box::new(Late {
                    open: open.clone(),
                    r: None,
                }),
            };
            Ok((open, r))
        });
        match r {
            Ok((open, r)) => v.push(Source {
                name,
                plain,
                skip: f.skip,
                r,
                open: Some(open),
                key: f.port().key(),
                schemas: f.schemas.clone(),
                select: f.select.clone(),
            }),
            Err(m) if f.skip => skipped.add(format!("{} (skipped)", named(&name, &m))),
            Err(m) => return Err(m),
        }
    }
    if v.is_empty() {
        let m = skipped.take().join("; ");
        return Err(format!("no input is left: {m}"));
    }
    Ok(v)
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
                    (_, "zip") => {
                        "unpack it first: gvnix unzip -p - MEMBER --port in=… | gvnix from FORMAT"
                    }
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
    /// As messages have it.
    pub name: String,
    /// As the column `source` has it: not quoted.
    pub plain: String,
    pub skip: bool,
    pub r: Box<dyn Read + Send>,
    /// To read it from its start again.
    pub open: Option<Open>,
    /// Its key or path, and the schemas to choose from.
    pub key: String,
    pub schemas: Arc<Vec<Choice>>,
    pub select: Option<Arc<Reshape>>,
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
    /// An empty piece is the end. Without one, the thread died.
    from: Receiver<io::Result<Vec<u8>>>,
    piece: Vec<u8>,
    at: usize,
    end: bool,
}

impl Read for Ahead {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.at == self.piece.len() && !self.end {
            match self.from.recv() {
                Ok(p) => (self.piece, self.at) = (p?, 0),
                Err(_) => return Err(io::Error::other("reading it stopped")),
            }
            self.end = self.piece.is_empty();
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
        named.push((s.name, s.plain, s.skip));
        inputs.push(s.r);
    }
    let t = Together { any: false, ..t };
    let r = spread(inputs, t, |mut r, to: &SyncSender<io::Result<Vec<u8>>>| {
        loop {
            let mut b = vec![0; PIECE];
            let mut end = false;
            let p = match r.read(&mut b) {
                Ok(n) => {
                    end = n == 0;
                    b.truncate(n);
                    Ok(b)
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => Err(e),
            };
            end |= p.is_err();
            if to.send(p).is_err() || end {
                return;
            }
        }
    })?;
    let all = r.now.into_iter().chain(r.from);
    Ok(named
        .into_iter()
        .zip(all)
        .map(|((name, plain, skip), from)| Source {
            name,
            plain,
            skip,
            r: Box::new(Ahead {
                from,
                piece: Vec::new(),
                at: 0,
                end: false,
            }),
            open: None,
            key: String::new(),
            schemas: Arc::default(),
            select: None,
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
            plain: name.into(),
            skip,
            r: Box::new(r),
            open: None,
            key: String::new(),
            schemas: Arc::default(),
            select: None,
        }
    }

    #[test]
    fn stars() {
        let yes = [
            ("a/*.gz", "a/b.gz"),
            ("a/*.gz", "a/.gz"),
            ("a/**.gz", "a/b/c.gz"),
            ("*", ""),
            ("a*b*c", "aXbYbZc"),
            ("2027/*/x", "2027/01/x"),
            ("a", "a"),
        ];
        for (p, n) in yes {
            assert!(fits(p.as_bytes(), n.as_bytes()), "{p} {n}");
        }
        let no = [
            ("a/*.gz", "a/b/c.gz"),
            ("a/*.gz", "a/b.gz.tmp"),
            ("a/*", "b/a/x"),
            ("a", "ab"),
            ("", "a"),
            ("*a", "b"),
        ];
        for (p, n) in no {
            assert!(!fits(p.as_bytes(), n.as_bytes()), "{p} {n}");
        }
        let long = "a".repeat(5000);
        assert!(!fits(
            "*a".repeat(40).as_bytes(),
            format!("{long}b").as_bytes()
        ));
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
        // often: which of the two ends first is a matter of chance
        for _ in 0..50 {
            let s = vec![src("good", false, &b"a\n"[..]), src("bad", false, Dies)];
            let r = Joined::new(read_ahead(s, t).unwrap(), Skipped::default())
                .read_to_string(&mut String::new());
            assert_eq!(r.unwrap_err().to_string(), "bad: reading it stopped");
        }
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

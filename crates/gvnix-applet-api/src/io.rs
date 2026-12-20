use std::io::{self, BufRead, BufReader, Read, Write};
use gvnix_core::Status;

/// Whether to keep going after an emit (04 §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    /// Downstream closed: return `Ok(Status::OK)` promptly.
    Stop,
}

/// One input port. M0: a byte stream.
pub struct Input {
    r: BufReader<Box<dyn Read + Send>>,
}

impl std::fmt::Debug for Input {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Input")
    }
}

impl Input {
    fn new(r: Box<dyn Read + Send>) -> Input {
        Input {
            r: BufReader::with_capacity(64 * 1024, r),
        }
    }

    /// Lines without their terminator (`b'\n'`, or `0` for `-z`).
    pub fn lines(&mut self, term: u8) -> LineIter<'_> {
        LineIter {
            input: self,
            term,
            buf: Vec::new(),
        }
    }

    /// Raw bytes, chunk by chunk (empty slice at EOF).
    pub fn chunk(&mut self) -> io::Result<&[u8]> {
        self.r.fill_buf()
    }

    /// Mark `n` bytes of the last chunk as consumed.
    pub fn consume(&mut self, n: usize) {
        self.r.consume(n);
    }
}

/// Iterator over the lines of an [`Input`].
pub struct LineIter<'a> {
    input: &'a mut Input,
    term: u8,
    buf: Vec<u8>,
}

impl LineIter<'_> {
    /// The next line, or `None` at EOF. (A lending iterator, so not `Iterator`.)
    pub fn next_line(&mut self) -> Option<io::Result<&[u8]>> {
        self.buf.clear();
        match self.input.r.read_until(self.term, &mut self.buf) {
            Ok(0) => None,
            Ok(_) => {
                if self.buf.last() == Some(&self.term) {
                    self.buf.pop();
                }
                Some(Ok(&self.buf))
            }
            Err(e) => Some(Err(e)),
        }
    }
}

/// One output port. M0: a byte stream.
pub struct Output {
    w: Box<dyn Write + Send>,
}

impl std::fmt::Debug for Output {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Output")
    }
}

impl Output {
    fn flow(r: io::Result<()>) -> Flow {
        match r {
            Ok(()) => Flow::Continue,
            Err(_) => Flow::Stop,
        }
    }

    /// Byte passthrough fast path.
    pub fn bytes(&mut self, b: &[u8]) -> Flow {
        Self::flow(self.w.write_all(b))
    }

    /// A text line; the terminator `\n` is added.
    pub fn line(&mut self, l: &[u8]) -> Flow {
        self.line_with(l, b'\n')
    }

    /// A text line with an explicit terminator (`b'\n'`, or `0` for `-z`).
    pub fn line_with(&mut self, l: &[u8], term: u8) -> Flow {
        Self::flow(self.w.write_all(l).and_then(|_| self.w.write_all(&[term])))
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        self.w.flush()
    }
}

/// The ports of one stage (04 §4). M0: stdin, stdout, stderr as byte streams.
#[derive(Debug)]
pub struct StageIo {
    input: Input,
    out: Output,
    err: Output,
    status: Status,
}

impl StageIo {
    /// Built by the dispatcher (or the test harness), never by applets.
    #[doc(hidden)]
    pub fn new(
        input: Box<dyn Read + Send>,
        out: Box<dyn Write + Send>,
        err: Box<dyn Write + Send>,
    ) -> StageIo {
        StageIo {
            input: Input::new(input),
            out: Output { w: out },
            err: Output { w: err },
            status: Status::OK,
        }
    }

    /// Input port `i` (0 = stdin). M0 has only port 0.
    pub fn input(&mut self, _i: usize) -> &mut Input {
        &mut self.input
    }

    /// The default data port.
    pub fn out(&mut self) -> &mut Output {
        &mut self.out
    }

    /// The error port (GNU-format messages in text mode).
    pub fn err(&mut self) -> &mut Output {
        &mut self.err
    }

    /// Records a non-fatal failure: the final status becomes `code` unless already worse.
    pub fn set_failed(&mut self, code: u8) {
        if self.status.is_ok() {
            self.status = Status::code(code);
        }
    }

    /// The status accumulated from soft errors (`Status::OK` if none).
    pub fn status(&self) -> Status {
        self.status
    }

    #[doc(hidden)]
    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()?;
        self.err.flush()
    }
}

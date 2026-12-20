//! The `TextFormatter` that prints netstat's socket tables.
//!
//! `run()` laid every socket out once, in the order net-tools' `main` would print it, and
//! keyed the line by the socket's inode; the plan's `WHERE` may drop rows before they reach
//! here, so the formatter keeps the lines in a pool and takes the one for each row it is
//! given (ss's pairing, 04 §9). The section banners and headers are netstat's, printed from
//! `run()`'s answer to `main`'s `if (!flag_arg || flag_tcp)` tests, so a section with no
//! sockets still prints its two header lines.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use gvnix_applet_api::prelude::*;

/// Which of netstat's sections a line belongs to, in `main`'s print order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Inet,
    Groups,
    Unix,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub inode: u64,
    pub section: Section,
    pub text: Vec<u8>,
}

#[derive(Clone, Debug, Default)]
pub struct RunState {
    pub lines: Vec<Line>,
    pub sections: Vec<(Section, Vec<u8>)>,
    /// Whether a table prints at all: `-h`/`-V` print only their own text.
    pub table: bool,
    pub failed: bool,
}

/// `run()`'s state, shared with the formatter (`text_formatter` is given only the
/// invocation, 04 §9).
#[derive(Clone, Default, Debug)]
pub struct Shared(Arc<Mutex<RunState>>);

impl Shared {
    pub fn set(&self, s: RunState) {
        *self.0.lock().unwrap_or_else(|p| p.into_inner()) = s;
    }
    pub fn set_sections(&self, sections: Vec<(Section, Vec<u8>)>) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).sections = sections;
    }
    pub fn set_lines(&self, lines: Vec<Line>) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).lines = lines;
    }
    pub fn get(&self) -> RunState {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
}

pub struct NetstatText {
    st: Shared,
    pool: Vec<Line>,
    filled: bool,
    table: bool,
    /// The rows that reached the formatter, each with the section `run()` put it in.
    out: Vec<(Section, Vec<u8>)>,
}

impl NetstatText {
    pub fn new(a: &crate::args::NetstatArgs) -> NetstatText {
        // `-h`, `-V`, a bad family and the other four modes print no socket table.
        let table =
            a.display.is_none() && a.af_error.is_none() && a.mode == crate::args::Mode::Sockets;
        NetstatText {
            st: a.state.clone(),
            pool: Vec::new(),
            filled: false,
            table,
            out: Vec::new(),
        }
    }

    fn fill(&mut self) {
        if !self.filled {
            self.pool = self.st.get().lines;
            self.filled = true;
        }
    }
}

impl TextFormatter for NetstatText {
    fn header(&mut self, _w: &mut TextWriter<'_>) -> io::Result<()> {
        self.fill();
        Ok(())
    }

    /// The row's line is the one `run()` laid out for the same inode.
    fn row(&mut self, r: &RowRef, _w: &mut TextWriter<'_>) -> io::Result<()> {
        let g = self.st.get();
        if g.failed {
            return Ok(());
        }
        self.fill();
        let inode = match r.get_named("inode") {
            Some(Value::U64(n)) => Some(*n),
            _ => None,
        };
        if let Some(p) = self.pool.iter().position(|l| Some(l.inode) == inode) {
            let l = self.pool.remove(p);
            self.out.push((l.section, l.text));
        }
        Ok(())
    }

    fn header_without_rows(&self) -> bool {
        self.table
    }

    /// Each enabled section's banner and header, then the rows kept for that section, in
    /// `run()`'s order.
    fn footer(&mut self, w: &mut TextWriter<'_>) -> io::Result<()> {
        let g = self.st.get();
        if g.failed || !self.table {
            return Ok(());
        }
        // The rows arrived in the plan's order; netstat prints them section by section,
        // each section in that order.
        let mut buf: Vec<u8> = Vec::new();
        for (sec, header) in &g.sections {
            buf.extend_from_slice(header);
            for (s, t) in self.out.iter() {
                if s == sec {
                    buf.extend_from_slice(t);
                }
            }
        }
        w.write_all(&buf)
    }
}

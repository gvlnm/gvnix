//! The C4.8 diamond: `tee → A`, `tee → B`, `join(A, B)`, built from test stages on threads
//! over the runner's edge plan. `tee` writes the same data to both branches; A and B pass
//! messages on; `join` reads its two inputs through `StageIo` (the multi-input helpers).

#![allow(dead_code)]

use bytes::Bytes;
use gvnix_applet_api::{InputSource, OutputTarget, StageIo};
use gvnix_core::{Frame, PortRef, Sequencer, Status};
use gvnix_plan::{EdgeKind, Graph};
use gvnix_ports::{InPort, OutPort};
use gvnix_runner::graph::Edges;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

pub const CHUNK: usize = 64 << 10;
/// Line length in the generated data (`%07d` + padding + `\n`).
pub const LINE: usize = 64;

/// `tee` (0) → A (1), B (2) → `join` (3): edges 0..4 = tee→A, tee→B, A→left, B→right.
pub fn diamond() -> Graph {
    let mut g = Graph::new(4);
    g.add_edge(0, "out", 1, "in");
    g.add_edge(0, "out_b", 2, "in");
    g.add_edge(1, "out", 3, "left");
    g.add_edge(2, "out", 3, "right");
    g.check().unwrap();
    g
}

/// Chunk `k`: `CHUNK / LINE` lines, each the global line number and padding.
pub fn chunk(k: usize) -> Bytes {
    let mut v = Vec::with_capacity(CHUNK);
    for j in 0..CHUNK / LINE {
        let n = k * (CHUNK / LINE) + j;
        let s = format!("{n:07}");
        v.extend_from_slice(s.as_bytes());
        v.resize(v.len() + LINE - 1 - s.len(), b'.');
        v.push(b'\n');
    }
    Bytes::from(v)
}

fn send_all(out: &mut Box<dyn OutPort>, seq: &mut Sequencer, body: Frame) -> bool {
    seq.wrap(body).into_iter().all(|m| out.send(m).is_ok())
}

fn tee(mut a: Box<dyn OutPort>, mut b: Box<dyn OutPort>, chunks: usize) {
    let (mut sa, mut sb) = (
        Sequencer::new(PortRef::new("out", 0)),
        Sequencer::new(PortRef::new("out_b", 1)),
    );
    for k in 0..chunks {
        let c = chunk(k);
        if !send_all(&mut a, &mut sa, Frame::Bytes(c.clone()))
            || !send_all(&mut b, &mut sb, Frame::Bytes(c))
        {
            return;
        }
    }
    send_all(&mut a, &mut sa, Frame::Eos(Status::OK));
    send_all(&mut b, &mut sb, Frame::Eos(Status::OK));
    a.close(Status::OK);
    b.close(Status::OK);
}

fn pass(mut i: Box<dyn InPort>, mut o: Box<dyn OutPort>) {
    let mut seq = Sequencer::new(PortRef::new("out", 0));
    while let Ok(Some(m)) = i.recv() {
        if !send_all(&mut o, &mut seq, m.body) {
            return;
        }
    }
    o.close(Status::OK);
}

/// How `join` reads.
#[derive(Clone, Copy, Debug)]
pub enum JoinMode {
    /// All of `left`, then all of `right`: the worst case for a diamond.
    DrainLeftFirst,
    /// `StageIo::lockstep`: one line from each input per step.
    Lockstep,
    /// `StageIo::select`: inputs in turn.
    Select,
}

/// What `join` saw: lines per input, and whether the content checked out.
#[derive(Debug, PartialEq, Eq)]
pub struct Seen {
    pub left: usize,
    pub right: usize,
}

fn check_line(l: &[u8], want: usize) {
    let s = format!("{want:07}");
    assert_eq!(&l[..s.len()], s.as_bytes(), "line {want}");
    assert_eq!(l.len(), LINE - 1, "line {want}");
}

fn join(left: Box<dyn InPort>, right: Box<dyn InPort>, mode: JoinMode) -> Seen {
    let mut io = StageIo::wire(
        "join",
        vec![
            ("left".into(), InputSource::Port(left)),
            ("right".into(), InputSource::Port(right)),
        ],
        OutputTarget::Null,
        OutputTarget::Null,
    );
    let mut seen = Seen { left: 0, right: 0 };
    match mode {
        JoinMode::DrainLeftFirst => {
            for (name, n) in [("left", &mut seen.left), ("right", &mut seen.right)] {
                let mut bytes = 0usize;
                let mut it = io.input_named(name).chunks();
                while let Some(c) = it.next_chunk() {
                    let c = c.unwrap();
                    // the start of each 64 KiB unit is a line start: spot-check it
                    if bytes % CHUNK == 0 && c.len() >= LINE {
                        check_line(&c[..LINE - 1], bytes / LINE);
                    }
                    bytes += c.len();
                }
                assert_eq!(bytes % LINE, 0);
                *n = bytes / LINE;
            }
        }
        JoinMode::Lockstep => {
            let mut st = io.lockstep(&["left", "right"], b'\n');
            while let Some(step) = st.next_step() {
                let step = step.unwrap();
                let [l, r] = step.as_slice() else { panic!() };
                let (l, r) = (l.as_ref().unwrap(), r.as_ref().unwrap());
                assert_eq!(l, r);
                check_line(l, seen.left);
                seen.left += 1;
                seen.right += 1;
            }
        }
        JoinMode::Select => {
            let mut st = io.select(b'\n');
            while let Some(item) = st.next_item() {
                let (i, l) = item.unwrap();
                let n = if i == 0 {
                    &mut seen.left
                } else {
                    &mut seen.right
                };
                check_line(&l, *n);
                *n += 1;
            }
        }
    }
    seen
}

/// Runs the diamond; `None` if it does not finish within `limit` (a deadlock: the stuck
/// threads are left behind).
pub fn run(edges: &Edges, chunks: usize, mode: JoinMode, limit: Duration) -> Option<Seen> {
    let (ta, ra) = edges.open(0);
    let (tb, rb) = edges.open(1);
    let (la, li) = edges.open(2);
    let (lb, ri) = edges.open(3);
    let (done_tx, done_rx) = mpsc::channel();
    thread::spawn(move || tee(ta, tb, chunks));
    thread::spawn(move || pass(ra, la));
    thread::spawn(move || pass(rb, lb));
    thread::spawn(move || {
        let _ = done_tx.send(join(li, ri, mode));
    });
    done_rx.recv_timeout(limit).ok()
}

pub fn spill_plan(dir: &std::path::Path) -> Edges {
    let e = Edges::plan(&diamond(), dir.to_path_buf());
    assert_eq!(
        (0..4).map(|i| e.kind(i)).collect::<Vec<_>>(),
        [
            EdgeKind::Bounded,
            EdgeKind::Bounded,
            EdgeKind::Spill,
            EdgeKind::Spill
        ]
    );
    e
}

/// The same graph with every edge bounded (what the runner did before C4.8).
pub fn bounded_plan(dir: &std::path::Path) -> Edges {
    Edges::plan(&Graph::new(0), dir.to_path_buf())
}

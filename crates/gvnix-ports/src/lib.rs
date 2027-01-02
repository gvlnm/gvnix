//! Ports and transports (02 §8). The pilot implements [`InProc`]: a bounded `crossbeam`
//! channel per edge, with the `Arc` handoff of messages (no serialization), and [`spill`]
//! edges for diamonds (C4.8): never blocking the writer, overflowing to a temporary file.
//!
//! `send` blocks while the channel is full (backpressure). [`SendError::Closed`] means the
//! reader is gone: the writer must stop promptly and succeed (`yes | head -1`). This replaces
//! SIGPIPE. Multiplexed transports (F3) carry several logical ports over one connection,
//! demultiplexed by `Envelope.port`; the traits already allow that.

pub mod spill;
pub mod uri;
pub use spill::{SpillConfig, SpillIn, SpillOut, SpillStats, spill_pair};
pub use uri::{
    HttpTarget, MqttTarget, NatsTarget, OnError, Packing, PortSpec, PortTarget, S3Target,
    SchemaFor, TelegramTarget, Unpacking, apply_params, check, parse_port_uri, split_host_port,
    valid_bucket,
};

use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use gvnix_core::{Message, Schema, Status};
use std::fmt;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// Why a send failed.
#[derive(Debug)]
pub enum SendError {
    /// The downstream reader is gone (replaces SIGPIPE).
    Closed,
    Io(io::Error),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Closed => f.write_str("downstream closed"),
            SendError::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for SendError {}

/// The receiving end of an edge.
pub trait InPort: Send {
    /// The schema announced on this port so far, if any.
    fn schema(&self) -> Option<Arc<Schema>>;
    /// The next message; `Ok(None)` once every sender is gone.
    fn recv(&mut self) -> io::Result<Option<Message>>;
    /// Whether [`recv`](Self::recv) would wait now: nothing queued and a sender still
    /// there (api-0.41). A stage flushes what it holds before waiting, so rows after a
    /// slow producer (`tail -f log --sql …`) come out as they arrive. `false` when the
    /// transport cannot tell.
    fn would_block(&self) -> bool {
        false
    }
}

/// The sending end of an edge.
pub trait OutPort: Send {
    /// Blocks while the channel is full.
    fn send(&mut self, m: Message) -> Result<(), SendError>;
    /// Ends the stream. The `Eos` frame itself is sent by the caller (it needs an
    /// envelope); `close` releases the channel so the reader sees the end.
    fn close(&mut self, st: Status);
    /// Whether the reader is gone, checked without sending (api-0.38, `tail -f` waiting
    /// for data). `false` when the transport cannot tell; a send then reports it.
    fn reader_gone(&self) -> bool {
        false
    }
}

/// Where a channel goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortAddr {
    Local,
    Unix(std::path::PathBuf),
    Shm(String),
    Remote(String),
}

/// What to open.
#[derive(Clone, Debug)]
pub struct ChannelSpec {
    pub addr: PortAddr,
    /// Capacity in messages (each message is a batch or a ~64 KiB chunk).
    pub capacity: usize,
}

impl ChannelSpec {
    /// The default in-process edge: 16 messages ≈ 1 MiB of bytes in flight.
    pub fn local() -> ChannelSpec {
        ChannelSpec {
            addr: PortAddr::Local,
            capacity: 16,
        }
    }
}

/// A way to connect two stages.
pub trait Transport: Send + Sync {
    fn open(&self, spec: &ChannelSpec) -> io::Result<(Box<dyn OutPort>, Box<dyn InPort>)>;
}

/// In-process transport: one bounded channel per edge.
#[derive(Clone, Copy, Debug, Default)]
pub struct InProc;

impl InProc {
    /// A typed pair, for callers that don't need trait objects.
    pub fn pair(capacity: usize) -> (InProcOut, InProcIn) {
        let (tx, rx) = bounded(capacity.max(1));
        let gone = Arc::new(AtomicBool::new(false));
        (
            InProcOut {
                tx: Some(tx),
                gone: gone.clone(),
            },
            InProcIn {
                rx,
                schema: None,
                gone,
            },
        )
    }
}

impl Transport for InProc {
    fn open(&self, spec: &ChannelSpec) -> io::Result<(Box<dyn OutPort>, Box<dyn InPort>)> {
        if spec.addr != PortAddr::Local {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "InProc only connects local stages",
            ));
        }
        let (o, i) = InProc::pair(spec.capacity);
        Ok((Box::new(o), Box::new(i)))
    }
}

/// Sending half of an [`InProc`] edge.
#[derive(Debug)]
pub struct InProcOut {
    tx: Option<Sender<Message>>,
    /// Set when the receiving half is dropped.
    gone: Arc<AtomicBool>,
}

impl OutPort for InProcOut {
    fn send(&mut self, m: Message) -> Result<(), SendError> {
        let Some(tx) = &self.tx else {
            return Err(SendError::Closed);
        };
        // Fast path without blocking; fall back to a blocking send when full.
        match tx.try_send(m) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(m)) => tx.send(m).map_err(|_| SendError::Closed),
            Err(TrySendError::Disconnected(_)) => Err(SendError::Closed),
        }
    }

    fn close(&mut self, _st: Status) {
        self.tx = None;
    }

    fn reader_gone(&self) -> bool {
        self.gone.load(Ordering::Acquire)
    }
}

/// Receiving half of an [`InProc`] edge.
#[derive(Debug)]
pub struct InProcIn {
    rx: Receiver<Message>,
    schema: Option<Arc<Schema>>,
    gone: Arc<AtomicBool>,
}

impl Drop for InProcIn {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Release);
    }
}

impl InPort for InProcIn {
    fn schema(&self) -> Option<Arc<Schema>> {
        self.schema.clone()
    }

    fn would_block(&self) -> bool {
        // crossbeam has no "disconnected" query: an empty, closed channel says true once
        // more, which costs one needless flush at the end
        self.rx.is_empty()
    }

    fn recv(&mut self) -> io::Result<Option<Message>> {
        match self.rx.recv() {
            Ok(m) => {
                if let gvnix_core::Frame::SchemaAnnounce(s) = &m.body {
                    self.schema = Some(s.clone());
                }
                Ok(Some(m))
            }
            Err(_) => Ok(None),
        }
    }
}

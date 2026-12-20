//! Building the edges of a stage graph (C4.8): bounded in-process channels, except where
//! [`gvnix_plan::Graph::edge_kinds`] found a diamond; those edges are spill edges that
//! overflow to the session's temporary directory.
//!
//! The `gvnix run` syntax is linear through M8, so today every graph is a chain and every edge
//! is bounded; graph syntax (F9) and multi-input applets (M5: `join`, `paste`, `comm`) get
//! their spill edges from here without further runner changes.

use gvnix_plan::{EdgeId, EdgeKind, Graph};
use gvnix_ports::{ChannelSpec, InPort, OutPort, SpillConfig};
use std::path::PathBuf;

/// The edge plan of one graph; each edge is opened when the runner wires it.
#[derive(Clone, Debug)]
pub struct Edges {
    kinds: Vec<EdgeKind>,
    spill: SpillConfig,
    capacity: usize,
}

impl Edges {
    pub fn plan(g: &Graph, spill_dir: PathBuf) -> Edges {
        Edges {
            kinds: g.edge_kinds(),
            spill: SpillConfig::new(spill_dir),
            capacity: ChannelSpec::local().capacity,
        }
    }

    /// Bytes a spill edge keeps in memory before it writes to disk.
    pub fn with_spill_mem(mut self, bytes: usize) -> Edges {
        self.spill.mem_limit = bytes;
        self
    }

    pub fn kind(&self, e: EdgeId) -> EdgeKind {
        self.kinds.get(e).copied().unwrap_or(EdgeKind::Bounded)
    }

    /// The two ends of edge `e`.
    pub fn open(&self, e: EdgeId) -> (Box<dyn OutPort>, Box<dyn InPort>) {
        match self.kind(e) {
            EdgeKind::Bounded => {
                let (o, i) = gvnix_ports::InProc::pair(self.capacity);
                (Box::new(o), Box::new(i))
            }
            EdgeKind::Spill => {
                let (o, i) = gvnix_ports::spill_pair(self.spill.clone());
                (Box::new(o), Box::new(i))
            }
        }
    }
}

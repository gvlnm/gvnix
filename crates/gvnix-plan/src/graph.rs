//! The stage graph (02 §2.4) and diamond detection (C4.8).
//!
//! A pipeline is a DAG of stages; the linear syntax builds the chain `0 → 1 → … → n-1`.
//! With bounded edges, a graph whose undirected shape has a cycle can deadlock: in
//! `tee → A`, `tee → B`, `join(A, B)`, a `join` that drains A first lets B's edge fill,
//! `tee` blocks on it, and A never ends. Every such cycle has a stage where two of its edges
//! come *in* (a multi-input stage); a wait cycle must pass through it as "the stage waits for
//! one input" plus "the other input's writer waits for the stage", and the second needs that
//! edge to be full. So [`Graph::edge_kinds`] makes every input edge of a multi-input stage
//! that lies on an undirected cycle a [`EdgeKind::Spill`] edge (never full: it overflows to
//! disk), and that breaks every possible wait cycle. All other edges stay bounded.
//!
//! The rule also covers shapes with no single fan-out stage, e.g. two sources that each feed
//! the same two multi-input stages.

use std::collections::BTreeSet;

pub type EdgeId = usize;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GraphEdge {
    pub from: usize,
    pub from_port: String,
    pub to: usize,
    pub to_port: String,
}

/// How the runner builds an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EdgeKind {
    /// A bounded channel (backpressure).
    Bounded,
    /// A spill edge: in memory up to a limit, then a temporary file; `send` never waits for
    /// the reader.
    Spill,
}

/// A multi-input stage on an undirected cycle, with the edges that spill.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diamond {
    pub join: usize,
    /// The nearest stages that two of `join`'s inputs both come from (may be empty: two
    /// separate sources can close a cycle too).
    pub forks: Vec<usize>,
    pub edges: Vec<EdgeId>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Graph {
    nodes: usize,
    edges: Vec<GraphEdge>,
}

impl Graph {
    pub fn new(nodes: usize) -> Graph {
        Graph {
            nodes,
            edges: Vec::new(),
        }
    }

    /// `0 → 1 → … → n-1`, through the default ports.
    pub fn chain(n: usize) -> Graph {
        let mut g = Graph::new(n);
        for i in 1..n {
            g.add_edge(i - 1, "out", i, "in");
        }
        g
    }

    pub fn nodes(&self) -> usize {
        self.nodes
    }

    pub fn edges(&self) -> &[GraphEdge] {
        &self.edges
    }

    pub fn add_edge(&mut self, from: usize, from_port: &str, to: usize, to_port: &str) -> EdgeId {
        self.edges.push(GraphEdge {
            from,
            from_port: from_port.into(),
            to,
            to_port: to_port.into(),
        });
        self.edges.len() - 1
    }

    /// Errors for edges to unknown stages, an input port fed twice, and directed cycles.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for e in &self.edges {
            if e.from >= self.nodes || e.to >= self.nodes {
                return Err(format!("edge {} → {}: no such stage", e.from, e.to));
            }
            if e.from == e.to {
                return Err(format!("stage {} feeds itself", e.from));
            }
            if !seen.insert((e.to, e.to_port.as_str())) {
                return Err(format!(
                    "input '{}' of stage {} is fed twice",
                    e.to_port, e.to
                ));
            }
        }
        if self.topo_order().is_none() {
            return Err("the stage graph has a cycle".into());
        }
        Ok(())
    }

    /// Stages in an order where every edge goes forward; `None` with a directed cycle.
    pub fn topo_order(&self) -> Option<Vec<usize>> {
        let mut indeg = vec![0usize; self.nodes];
        for e in &self.edges {
            indeg[e.to] += 1;
        }
        let mut ready: Vec<usize> = (0..self.nodes).filter(|&n| indeg[n] == 0).collect();
        ready.reverse();
        let mut order = Vec::with_capacity(self.nodes);
        while let Some(n) = ready.pop() {
            order.push(n);
            for e in self.edges.iter().filter(|e| e.from == n) {
                indeg[e.to] -= 1;
                if indeg[e.to] == 0 {
                    ready.push(e.to);
                }
            }
        }
        (order.len() == self.nodes).then_some(order)
    }

    /// Whether removing edge `skip` disconnects its two ends (ignoring direction).
    fn is_bridge(&self, skip: EdgeId) -> bool {
        let (a, b) = (self.edges[skip].from, self.edges[skip].to);
        let mut seen = vec![false; self.nodes];
        let mut stack = vec![a];
        seen[a] = true;
        while let Some(n) = stack.pop() {
            if n == b {
                return false;
            }
            for (i, e) in self.edges.iter().enumerate() {
                if i == skip {
                    continue;
                }
                let m = if e.from == n {
                    e.to
                } else if e.to == n {
                    e.from
                } else {
                    continue;
                };
                if !seen[m] {
                    seen[m] = true;
                    stack.push(m);
                }
            }
        }
        true
    }

    fn ancestors(&self, n: usize) -> BTreeSet<usize> {
        let mut out = BTreeSet::new();
        let mut stack = vec![n];
        while let Some(x) = stack.pop() {
            for e in self.edges.iter().filter(|e| e.to == x) {
                if out.insert(e.from) {
                    stack.push(e.from);
                }
            }
        }
        out
    }

    /// Every multi-input stage on an undirected cycle, in stage order.
    pub fn diamonds(&self) -> Vec<Diamond> {
        let on_cycle: Vec<bool> = (0..self.edges.len()).map(|i| !self.is_bridge(i)).collect();
        let mut out = Vec::new();
        for join in 0..self.nodes {
            let ins: Vec<EdgeId> = (0..self.edges.len())
                .filter(|&i| self.edges[i].to == join && on_cycle[i])
                .collect();
            if ins.len() < 2 {
                continue;
            }
            // the nearest stages that both of two inputs come from
            let up: Vec<BTreeSet<usize>> = ins
                .iter()
                .map(|&i| {
                    let mut a = self.ancestors(self.edges[i].from);
                    a.insert(self.edges[i].from);
                    a
                })
                .collect();
            let mut forks = BTreeSet::new();
            for x in 0..up.len() {
                for y in x + 1..up.len() {
                    let common: BTreeSet<usize> = up[x].intersection(&up[y]).copied().collect();
                    for &c in &common {
                        let below = common
                            .iter()
                            .any(|&d| d != c && self.ancestors(d).contains(&c));
                        if !below {
                            forks.insert(c);
                        }
                    }
                }
            }
            let forks = forks.into_iter().collect();
            out.push(Diamond {
                join,
                forks,
                edges: ins,
            });
        }
        out
    }

    /// The kind of every edge, by [`EdgeId`].
    pub fn edge_kinds(&self) -> Vec<EdgeKind> {
        let mut k = vec![EdgeKind::Bounded; self.edges.len()];
        for d in self.diamonds() {
            for e in d.edges {
                k[e] = EdgeKind::Spill;
            }
        }
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spills(g: &Graph) -> Vec<EdgeId> {
        g.edge_kinds()
            .iter()
            .enumerate()
            .filter(|(_, k)| **k == EdgeKind::Spill)
            .map(|(i, _)| i)
            .collect()
    }

    #[test]
    fn chain_has_no_diamonds() {
        let g = Graph::chain(5);
        g.check().unwrap();
        assert!(g.diamonds().is_empty());
        assert!(spills(&g).is_empty());
        assert_eq!(g.topo_order().unwrap(), vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn tee_two_branches_join() {
        // 0 src → 1 tee → {2 A, 3 B} → 4 join → 5 sink
        let mut g = Graph::new(6);
        g.add_edge(0, "out", 1, "in");
        g.add_edge(1, "out", 2, "in");
        g.add_edge(1, "out_b", 3, "in");
        let l = g.add_edge(2, "out", 4, "left");
        let r = g.add_edge(3, "out", 4, "right");
        g.add_edge(4, "out", 5, "in");
        g.check().unwrap();
        assert_eq!(
            g.diamonds(),
            vec![Diamond {
                join: 4,
                forks: vec![1],
                edges: vec![l, r]
            }]
        );
        assert_eq!(spills(&g), vec![l, r]);
    }

    #[test]
    fn direct_fan_out_into_both_inputs() {
        // tee's two outputs straight into paste's two inputs
        let mut g = Graph::new(3);
        let a = g.add_edge(0, "out", 1, "in");
        let b = g.add_edge(1, "out", 2, "in0");
        let c = g.add_edge(1, "out_b", 2, "in1");
        g.check().unwrap();
        assert_eq!(spills(&g), vec![b, c]);
        let _ = a;
    }

    #[test]
    fn fan_in_of_independent_sources_is_not_a_diamond() {
        // two separate producers into one join: no cycle, nothing can deadlock
        let mut g = Graph::new(3);
        g.add_edge(0, "out", 2, "left");
        g.add_edge(1, "out", 2, "right");
        assert!(g.diamonds().is_empty());
        // fan-out without fan-in: plain backpressure
        let mut g = Graph::new(3);
        g.add_edge(0, "out", 1, "in");
        g.add_edge(0, "out_b", 2, "in");
        assert!(spills(&g).is_empty());
    }

    #[test]
    fn crossed_sources_have_no_fork_but_still_spill() {
        // u → J, v → J, u → X, v → X: J drains u, X drains v ⇒ deadlock with bounded edges
        let mut g = Graph::new(4);
        let uj = g.add_edge(0, "out", 2, "left");
        let vj = g.add_edge(1, "out", 2, "right");
        let ux = g.add_edge(0, "out_b", 3, "left");
        let vx = g.add_edge(1, "out_b", 3, "right");
        let d = g.diamonds();
        assert_eq!(d.len(), 2);
        assert!(d.iter().all(|d| d.forks.is_empty()));
        assert_eq!(spills(&g), vec![uj, vj, ux, vx]);
    }

    #[test]
    fn only_the_cycle_edges_of_a_join_spill() {
        // 0 → 1 → {2, 3} → 4(left,right) and an independent 5 → 4(extra)
        let mut g = Graph::new(6);
        g.add_edge(0, "out", 1, "in");
        g.add_edge(1, "out", 2, "in");
        g.add_edge(1, "out_b", 3, "in");
        let l = g.add_edge(2, "out", 4, "left");
        let r = g.add_edge(3, "out", 4, "right");
        g.add_edge(5, "out", 4, "extra");
        assert_eq!(spills(&g), vec![l, r]);
    }

    #[test]
    fn nested_diamonds() {
        // 0 → {1, 2}; 1 → {3, 4}; 3,4 → 5; 5,2 → 6
        let mut g = Graph::new(7);
        g.add_edge(0, "out", 1, "in");
        g.add_edge(0, "out_b", 2, "in");
        g.add_edge(1, "out", 3, "in");
        g.add_edge(1, "out_b", 4, "in");
        let a = g.add_edge(3, "out", 5, "left");
        let b = g.add_edge(4, "out", 5, "right");
        let c = g.add_edge(5, "out", 6, "left");
        let d = g.add_edge(2, "out", 6, "right");
        let ds = g.diamonds();
        assert_eq!(ds.len(), 2);
        assert_eq!(ds[0].forks, vec![1]);
        assert_eq!(ds[1].forks, vec![0]);
        assert_eq!(spills(&g), vec![a, b, c, d]);
    }

    #[test]
    fn check_rejects_bad_graphs() {
        let mut g = Graph::new(2);
        g.add_edge(0, "out", 1, "in");
        g.add_edge(1, "out", 0, "in");
        assert!(g.check().unwrap_err().contains("cycle"));
        let mut g = Graph::new(3);
        g.add_edge(0, "out", 2, "in");
        g.add_edge(1, "out", 2, "in");
        assert!(g.check().unwrap_err().contains("fed twice"));
        let mut g = Graph::new(1);
        g.add_edge(0, "out", 3, "in");
        assert!(g.check().is_err());
    }
}

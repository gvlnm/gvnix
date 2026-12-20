// upstream: vendor/uutils-coreutils/src/uu/tsort/src/tsort.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Graph`,
// `Node`, `add_edge`, `remove_edge`, `run_tsort`, `find_next_node`, `find_and_break_cycle`)
// and src/uu/tsort/src/interner.rs (`ByteInterner`, `Sym`, the byte arena,
// `finish_interning`) — approach 2: adapted.
// "This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code." (MIT)
//
// Kept from upstream: the shape (an interner of raw byte names plus a graph of `Sym`s; a
// queue of the nodes with no predecessor; a successor list per node; the loop report on
// stderr while every node still goes to stdout; `finish_interning` dropping the lookup
// table once the input is read); `add_edge` skipping a self-pair, `remove_edge` dropping
// one successor entry and the queue order being the name order.
//
// Changed, because GNU 9.4 answers differently where the two differ (§7 of the spec card
// says GNU wins; each row is measured, see UPSTREAM.md):
//   - the queue is refilled by a fresh scan of every node (`tsort.c`'s T4, which runs again
//     each round) instead of only the node freed by breaking a loop, so a node whose count
//     reaches zero through a loop break is found by the scan like any other;
//   - successor lists are prepended (GNU's `record_relation`) and walked in that order,
//     which is the order a loop is broken in;
//   - the loop is found by GNU's `detect_loop` walk (chains nodes through `qlink` and
//     retraces the chain) rather than upstream's DFS, because the members, their order and
//     which relation is removed all differ;
//   - `walk_tree` becomes a vector of the nodes in name order, and the tree's balancing is
//     gone; `-w` (the no-op option) is not implemented here at all, see `args.rs`;
//   - no `hashbrown`/`rustc_hash` (spec card §11): the lookup table is this file's own
//     open-addressed table, hashed with FNV-1a;
//   - the diagnostics and exit status go through `StageIo` (04 §9), not `uucore`'s `show!`.

/// A node: the number of an interned name.
pub type Sym = usize;

/// GNU's null pointer in the `qlink`/`top`/`next` arrays.
const NIL: usize = usize::MAX;

/// What a run hands back to the caller for each thing GNU does. `run()` implements it over
/// `StageIo`, which is what decides the text of `<applet>: …` and the exit status.
pub trait Sink {
    /// T5: `puts (head->str)` — one node of the total order, in output order.
    /// `false` ends the run (04 §9: the downstream went away, or the run was cancelled).
    fn node(&mut self, name: &[u8]) -> bool;

    /// T8: `error (0, 0, _("%s: input contains a loop:"), quotef (file))`.
    fn loop_reported(&mut self);

    /// T8: `error (0, 0, "%s", (loop->str))` — one member of a loop, in the order GNU's
    /// retrace reaches them. `false` ends the run.
    fn loop_member(&mut self, name: &[u8]) -> bool;
}

/// The run stopped because the sink could not take what the algorithm produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped;

/// The names, the edges and the counts of one input, as `tsort.c` keeps them.
#[derive(Default)]
pub struct Graph {
    /// The interned names, back to back (upstream's `bytes`).
    names: Vec<u8>,
    /// Boundaries of `names`: node `k` is `names[bounds[k]..bounds[k + 1]]` (upstream's
    /// `offsets`, with the same leading sentinel).
    bounds: Vec<u64>,
    /// Open-addressed `name -> Sym` table: a slot is `NIL` when free (upstream's `table`).
    table: Vec<usize>,
    table_mask: usize,
    /// The nodes in ascending name order: what `walk_tree` walks in GNU (its balanced tree
    /// compares with `strcmp`), so this one vector serves T4, T8 and the loop walk.
    order: Vec<Sym>,
    /// `count` of `struct item`: the predecessors left unprinted.
    count: Vec<u32>,
    /// `printed` of `struct item`.
    printed: Vec<bool>,
    /// `qlink` of `struct item`: the T4 queue, and the chain `detect_loop` walks.
    qlink: Vec<usize>,
    /// `top` of `struct item`: the head of the successor list.
    top: Vec<usize>,
    /// The successor records (`struct successor`), `suc` and `next` side by side.
    suc: Vec<Sym>,
    next: Vec<usize>,
    /// The node seen by the last token, `j` of `tsort.c`'s main loop. `Some` between a pair's
    /// first token and its second, and after an odd last token.
    prev: Option<Sym>,
    /// `loop` of `tsort.c`: the head of the chain `detect_loop` is building.
    loop_head: Option<Sym>,
}

impl Graph {
    pub fn new() -> Graph {
        Graph {
            bounds: vec![0],
            table: vec![NIL; 8],
            table_mask: 7,
            ..Default::default()
        }
    }

    /// The name of a node: the token's bytes up to the first NUL, which is what GNU's
    /// `search_item` stores (`k->str = xstrdup (str)` of a `str` that came from
    /// `readtoken`, and `puts` stops at the NUL).
    pub fn name(&self, k: Sym) -> &[u8] {
        let lo = self.bounds[k] as usize;
        let hi = self.bounds[k + 1] as usize;
        &self.names[lo..hi]
    }

    pub fn nodes(&self) -> usize {
        self.bounds.len() - 1
    }

    /// Whether the tokens pair up. GNU tests it as `if (k != nullptr)` after the read loop
    /// and exits 1 before sorting anything.
    pub fn odd_tokens(&self) -> bool {
        self.prev.is_some()
    }

    /// T2: the node for the next token, and T3: record the relation with the previous one.
    pub fn add_token(&mut self, token: &[u8]) {
        let k = self.intern(token);
        if let Some(j) = self.prev.take() {
            // T3. Record the relation.
            self.add_edge(j, k);
        } else {
            self.prev = Some(k);
        }
    }

    /// `search_item`: the node named `token`, created if it is new.
    fn intern(&mut self, token: &[u8]) -> Sym {
        // The name is the C string: the bytes before the first NUL, so `a\0b` and `a\0c` and
        // plain `a` are all the node `a`, and no name ever holds a NUL.
        let name = match token.iter().position(|&b| b == 0) {
            Some(i) => &token[..i],
            None => token,
        };
        let hash = fnv(name);
        let mut i = hash as usize & self.table_mask;
        loop {
            match self.table[i] {
                NIL => break,
                k if self.name(k) == name => return k,
                _ => i = (i + 1) & self.table_mask,
            }
        }
        let k = self.nodes();
        self.names.extend_from_slice(name);
        self.bounds.push(self.names.len() as u64);
        self.count.push(0);
        self.printed.push(false);
        self.qlink.push(NIL);
        self.top.push(NIL);
        self.table[i] = k;
        if self.nodes() * 2 > self.table.len() {
            self.grow_table();
        }
        k
    }

    /// Rebuild the lookup table at twice the size. The hashes come from the names again,
    /// as upstream's `insert_unique` hasher callback does.
    fn grow_table(&mut self) {
        let len = self.table.len() * 2;
        let mut table = vec![NIL; len];
        let mask = len - 1;
        for k in 0..self.nodes() {
            let mut i = fnv(self.name(k)) as usize & mask;
            while table[i] != NIL {
                i = (i + 1) & mask;
            }
            table[i] = k;
        }
        self.table = table;
        self.table_mask = mask;
    }

    /// Drop the `name -> Sym` table: T1 onwards only needs the nodes (upstream's
    /// `finish_interning`).
    pub fn finish_interning(&mut self) {
        self.table = Vec::new();
        self.table_mask = 0;
    }

    /// T3: `record_relation` — `k->count++` and the new successor prepended to `j->top`, so
    /// the lists run newest-first exactly as GNU's do. A self-pair is not a relation
    /// (`if (!STREQ (j->str, k->str))`), which is why `a a` is one node and no loop.
    fn add_edge(&mut self, j: Sym, k: Sym) {
        if j == k {
            return;
        }
        self.count[k] += 1;
        self.suc.push(k);
        self.next.push(self.top[j]);
        self.top[j] = self.suc.len() - 1;
    }

    /// T1–T8 of `tsort.c`: the total order to `node`, every loop reported as GNU reports it.
    ///
    /// `order` is built once here, in ascending name bytes: GNU keeps the nodes in a
    /// balanced tree ordered by `strcmp` and walks it in order at T4 and at T8, and the
    /// queue that T5 drains is that walk's order. `std`'s slice order is the same relation,
    /// byte for byte with the shorter prefix first.
    pub fn toposort(&mut self, sink: &mut dyn Sink) -> Result<(), Stopped> {
        self.build_order();
        let mut n_strings = self.nodes();
        while n_strings > 0 {
            // T4. Scan for zeros. The whole walk runs again in every round, so a node whose
            // count fell to zero through a loop break (T8) joins the queue here.
            let mut head = NIL;
            let mut zeros = NIL;
            for i in 0..self.order.len() {
                let k = self.order[i];
                if self.count[k] == 0 && !self.printed[k] {
                    if head == NIL {
                        head = k;
                    } else {
                        self.qlink[zeros] = k;
                    }
                    zeros = k;
                }
            }

            while head != NIL {
                // T5. Output front of queue.
                if !sink.node(self.name(head)) {
                    return Err(Stopped);
                }
                self.printed[head] = true;
                n_strings -= 1;

                // T6. Erase relations.
                let mut p = self.top[head];
                while p != NIL {
                    let s = self.suc[p];
                    self.count[s] -= 1;
                    if self.count[s] == 0 {
                        self.qlink[zeros] = s;
                        zeros = s;
                    }
                    p = self.next[p];
                }

                // T7. Remove from queue.
                head = self.qlink[head];
            }

            // T8. End of process: something is left, so the input contains a loop. GNU
            // reports it once and then walks the tree until a walk leaves no chain open:
            //     do walk_tree (root, detect_loop); while (loop);
            // A chain usually needs more than one walk to close, which is why the header is
            // not printed per break.
            if n_strings > 0 {
                sink.loop_reported();
                loop {
                    self.walk_detect_loop(sink)?;
                    if self.loop_head.is_none() {
                        break;
                    }
                }
            }
        }
        Ok(())
    }

    /// `walk_tree (root, detect_loop)`: the nodes in name order, stopping at the first one
    /// that completes a loop. The chain `loop_head` is kept between the walks of one T8 —
    /// that is how a loop that is reached in several walks still comes out in one piece —
    /// and a walk that finds a loop leaves it null, which is what ends the T8 loop.
    fn walk_detect_loop(&mut self, sink: &mut dyn Sink) -> Result<(), Stopped> {
        for i in 0..self.order.len() {
            if self.detect_one(self.order[i], sink)? {
                return Ok(());
            }
        }
        Ok(())
    }

    /// GNU's `detect_loop (k)`: follow the chain of nodes that lead to the node already
    /// being walked, and when it closes, print it and remove the relation that closed it.
    fn detect_one(&mut self, k: Sym, sink: &mut dyn Sink) -> Result<bool, Stopped> {
        if self.count[k] == 0 {
            return Ok(false);
        }
        let Some(loop_head) = self.loop_head else {
            // Start traversing the graph at K.
            self.loop_head = Some(k);
            return Ok(false);
        };

        // `p` of the C code: the slot holding the successor being looked at, `&k->top`
        // first and then `&(*p)->next`.
        let mut slot = Slot::Head(k);
        loop {
            let Some(s) = self.slot(&slot) else { break };
            if self.suc[s] == loop_head {
                if self.qlink[k] != NIL {
                    // We have found a loop. Retrace our steps, printing the members, until
                    // we meet K again — and there remove the relation that closed it.
                    let mut loop_sym = Some(loop_head);
                    while let Some(l) = loop_sym {
                        let tmp = self.qlink[l];
                        if !sink.loop_member(self.name(l)) {
                            return Err(Stopped);
                        }
                        if l == k {
                            let rec = self.suc[s];
                            self.count[rec] -= 1;
                            self.set_slot(&slot, self.next[s]);
                            break;
                        }
                        self.qlink[l] = NIL;
                        loop_sym = next_sym(tmp);
                    }
                    // Tidy things up since we might have to detect another loop. In GNU the
                    // walk starts again from wherever `loop` was left: at K after the break,
                    // or nowhere if the retrace ran off the chain.
                    while let Some(l) = loop_sym {
                        let tmp = self.qlink[l];
                        self.qlink[l] = NIL;
                        loop_sym = next_sym(tmp);
                    }
                    // "If the loop was found, the global variable LOOP will be null": this
                    // is what ends the T8 walk loop.
                    self.loop_head = None;
                    // Since we have found the loop, stop walking the tree.
                    return Ok(true);
                } else {
                    // Not closed yet: K leads to what is being walked.
                    self.qlink[k] = loop_head;
                    self.loop_head = Some(k);
                    break;
                }
            }
            slot = Slot::Record(s);
        }
        Ok(false)
    }

    /// The successor record a slot points at, `*p`, or `None` for GNU's null end of list.
    fn slot(&self, slot: &Slot) -> Option<usize> {
        let v = match *slot {
            Slot::Head(k) => self.top[k],
            Slot::Record(s) => self.next[s],
        };
        if v == NIL { None } else { Some(v) }
    }

    /// `*p = …`
    fn set_slot(&mut self, slot: &Slot, v: usize) {
        match *slot {
            Slot::Head(k) => self.top[k] = v,
            Slot::Record(s) => self.next[s] = v,
        }
    }

    fn build_order(&mut self) {
        let names = &self.names;
        let bounds = &self.bounds;
        self.order = (0..self.nodes()).collect();
        self.order.sort_unstable_by(|a, b| {
            let sl = |k: &Sym| {
                let (lo, hi) = (bounds[*k] as usize, bounds[*k + 1] as usize);
                &names[lo..hi]
            };
            sl(a).cmp(sl(b))
        });
    }
}

/// GNU's `loop = tmp`, with the null pointer spelled `NIL`.
fn next_sym(v: usize) -> Option<Sym> {
    if v == NIL { None } else { Some(v) }
}

/// `struct successor **p`: which field of the graph holds the record being looked at.
#[derive(Clone, Copy)]
enum Slot {
    /// `&k->top`, the head of K's list.
    Head(Sym),
    /// `&s->next` of the record just looked at.
    Record(usize),
}

/// The hash of a name: FNV-1a over the bytes. Deterministic, which is what makes the table
/// layout (and so nothing observable) independent of the run.
fn fnv(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &x in b {
        h ^= u64::from(x);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Collect a run: the nodes, the loop members, and whether a loop was reported.
    #[derive(Default)]
    struct Collect {
        nodes: Vec<Vec<u8>>,
        members: Vec<Vec<u8>>,
        loops: usize,
        stop_after: Option<usize>,
    }

    impl Sink for Collect {
        fn node(&mut self, name: &[u8]) -> bool {
            self.nodes.push(name.to_vec());
            self.stop_after.is_none_or(|n| self.nodes.len() < n)
        }
        fn loop_reported(&mut self) {
            self.loops += 1;
        }
        fn loop_member(&mut self, name: &[u8]) -> bool {
            self.members.push(name.to_vec());
            self.stop_after.is_none_or(|n| self.members.len() < n)
        }
    }

    /// GNU's read loop: the tokens of `input` into the graph.
    fn graph_of(input: &[u8]) -> Graph {
        let mut g = Graph::new();
        let mut t = crate::upstream::parser::Tokens::default();
        t.feed(input, |tok| g.add_token(tok));
        t.finish(|tok| g.add_token(tok));
        g
    }

    fn run(input: &[u8]) -> (Vec<Vec<u8>>, Vec<Vec<u8>>, usize) {
        let mut g = graph_of(input);
        let mut c = Collect::default();
        g.toposort(&mut c).expect("run");
        (c.nodes, c.members, c.loops)
    }

    fn names(v: &[Vec<u8>]) -> Vec<String> {
        v.iter()
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect()
    }

    /// Spec card §7 pitfall 2, both examples, measured with `cargo xtask gnu-run tsort`.
    /// The queue is in name order, not first-seen order: `z y` / `x w` prints `x z w y`.
    #[test]
    fn two_chains_come_out_in_name_order() {
        let (out, members, loops) = run(b"x y\nz w\n");
        assert_eq!(names(&out), ["x", "z", "y", "w"]);
        assert_eq!((members.len(), loops), (0, 0));
    }

    /// GNU's own comment on the order, `tsort.c`'s `scan_zeros`: the nodes are taken in the
    /// order the balanced tree holds them, which is `strcmp` order. This is the case where
    /// first-seen and name order differ (`x` is the name of the second pair's first node).
    #[test]
    fn name_order_beats_first_seen_order() {
        assert_eq!(names(&run(b"z y\nx w\n").0), ["x", "z", "w", "y"]);
        // …and a name that is a prefix of another sorts first, as `strcmp` says.
        assert_eq!(names(&run(b"a b\naa bb\n").0), ["a", "aa", "b", "bb"]);
        assert_eq!(names(&run(b"a b\naa b\n").0), ["a", "aa", "b"]);
    }

    /// The card's second example (`a b c d` / `b e`): a node freed while the queue is being
    /// drained goes behind everything already queued.
    #[test]
    fn a_branch_prints_before_its_successor() {
        let (out, _, _) = run(b"a b c d\nb e\n");
        assert_eq!(names(&out), ["a", "c", "b", "d", "e"]);
    }

    #[test]
    fn a_chain_is_itself() {
        assert_eq!(names(&run(b"a b\nb c\n").0), ["a", "b", "c"]);
    }

    /// Pitfall 3: a self-pair is a node, not a loop.
    #[test]
    fn a_self_pair_is_one_node() {
        let (out, members, loops) = run(b"a a\n");
        assert_eq!(names(&out), ["a"]);
        assert_eq!((members.len(), loops), (0, 0));
        // several of them, and a mix: still no loop
        let (out, members, loops) = run(b"a a\nb b\nc c\n");
        assert_eq!(names(&out), ["a", "b", "c"]);
        assert_eq!((members.len(), loops), (0, 0));
    }

    /// Pitfall 4: `b a` / `a b` / `c c`. The loop members and the node order are both
    /// measured output.
    #[test]
    fn a_loop_is_reported_and_every_node_is_still_printed() {
        let (out, members, loops) = run(b"b a\na b\nc c\n");
        assert_eq!(names(&members), ["a", "b"]);
        assert_eq!(loops, 1);
        assert_eq!(names(&out), ["c", "a", "b"]);
    }

    #[test]
    fn a_three_cycle_is_printed_from_where_the_chain_closes() {
        let (out, members, loops) = run(b"a b\nb c\nc a\n");
        assert_eq!(loops, 1);
        assert_eq!(names(&members), ["a", "b", "c"]);
        assert_eq!(names(&out), ["a", "b", "c"]);
    }

    /// The upstream fixture `call_graph.txt` has this shape; GNU prints the members of the
    /// loop as `b`, `c` (measured), and the relation it removes is the one from the last
    /// member back to the first.
    #[test]
    fn a_loop_inside_a_larger_graph() {
        let (out, members, loops) = run(b"a b\nb c\nc d\nc b\n");
        assert_eq!(names(&members), ["b", "c"]);
        assert_eq!(loops, 1);
        assert_eq!(names(&out), ["a", "b", "c", "d"]);
    }

    #[test]
    fn two_loops_are_reported_one_per_round() {
        let (out, members, loops) = run(b"a b\nb c\nc b\nb d\nd b\n");
        assert_eq!(loops, 2);
        assert_eq!(names(&members), ["b", "c", "b", "d"]);
        assert_eq!(names(&out), ["a", "b", "d", "c"]);
    }

    /// A node outside the loop that points into it: the loop is closed only by the second
    /// walk of the same T8, so there is still one report. Measured with
    /// `target/scratch/ts/loopext`.
    #[test]
    fn a_loop_needs_several_walks_but_is_reported_once() {
        let (out, members, loops) = run(b"x a\na b\nb a\n");
        assert_eq!(loops, 1);
        assert_eq!(names(&members), ["a", "b"]);
        assert_eq!(names(&out), ["x", "a", "b"]);
    }

    /// NUL is not a name byte: `a\0b` and `a\0c` are both the node `a`, so their pair is a
    /// self-pair. Measured with `stdin-nul-bytes`/`stdin-binary-nul`.
    #[test]
    fn a_name_stops_at_the_first_nul() {
        let (out, _, _) = run(b"a\0b a\0c\n");
        assert_eq!(names(&out), ["a"]);
        let (out, _, _) = run(b"a\0b\x20c\n");
        assert_eq!(names(&out), ["a", "c"]);
    }

    /// The tokens are bytes: nothing here is UTF-8 and nothing is lost.
    #[test]
    fn names_are_bytes() {
        let (out, _, _) = run(b"\xff\xfe \x80\x81\n");
        assert_eq!(out, vec![vec![0xff, 0xfe], vec![0x80, 0x81]]);
    }

    #[test]
    fn duplicate_relations_are_one_relation_each() {
        // GNU counts a predecessor per relation, so `a b` twice means two for `b`; the
        // order still comes out the same because both are freed when `a` is printed.
        let (out, _, loops) = run(b"a b\na b\nb c\nb c\n");
        assert_eq!(names(&out), ["a", "b", "c"]);
        assert_eq!(loops, 0);
    }

    #[test]
    fn an_empty_graph_prints_nothing() {
        let (out, members, loops) = run(b"   \n\t ");
        assert!(out.is_empty() && members.is_empty() && loops == 0);
    }

    #[test]
    fn odd_tokens_is_told_by_the_graph_not_the_printer() {
        assert!(!graph_of(b"a b c d").odd_tokens());
        assert!(graph_of(b"a b c").odd_tokens());
        assert!(graph_of(b"a").odd_tokens());
        assert!(!graph_of(b"").odd_tokens());
    }

    /// A sink that stops ends the run at once, with the nodes it took already given.
    #[test]
    fn a_sink_that_stops_ends_the_run() {
        let mut g = graph_of(b"a b\nb c\nc d\nd e\n");
        let mut c = Collect {
            stop_after: Some(2),
            ..Default::default()
        };
        assert_eq!(g.toposort(&mut c), Err(Stopped));
        assert_eq!(names(&c.nodes), ["a", "b"]);
    }

    /// Nothing of a loop comes out on stdout before the report, so this stops on the first
    /// member: the queue was empty and T8 began the round.
    #[test]
    fn a_sink_that_stops_mid_loop_ends_the_run() {
        let mut g = graph_of(b"a b\nb a\n");
        let mut c = Collect {
            stop_after: Some(1),
            ..Default::default()
        };
        assert_eq!(g.toposort(&mut c), Err(Stopped));
        assert!(c.nodes.is_empty());
        assert_eq!(names(&c.members), ["a"]);
    }

    /// `finish_interning` drops the table; the names are still there.
    #[test]
    fn interning_can_be_finished_and_the_names_kept() {
        let mut g = graph_of(b"a b\nb c\n");
        g.finish_interning();
        assert!(g.table.is_empty());
        assert_eq!(g.name(0), b"a");
        assert_eq!(g.name(2), b"c");
        assert_eq!(names(&run(b"a b\nb c\n").0), ["a", "b", "c"]);
    }

    /// The table grows and re-hashes; names must still be found, and no node doubled.
    #[test]
    fn interning_survives_the_table_growing() {
        let mut input = Vec::new();
        for i in 0..500u32 {
            input.extend_from_slice(format!("n{i} m{i}\n").as_bytes());
        }
        let mut g = graph_of(&input);
        assert_eq!(g.nodes(), 1000, "no name was interned twice");
        let mut c = Collect::default();
        g.toposort(&mut c).expect("run");
        assert_eq!(c.nodes.len(), 1000);
        // No `m` is a predecessor of anything, so the first T4 queue is all 500 `n`s in name
        // order ("n0" < "n1" < "n10" < "n100" < …). Printing one drops its `m` to zero, which
        // joins the tail of the queue (T6): the `m`s come out after all the `n`s, in the
        // order their `n`s did.
        let got = names(&c.nodes);
        let (ns, ms): (Vec<String>, Vec<String>) =
            got.into_iter().partition(|n| n.starts_with('n'));
        let mut sorted = ns.clone();
        sorted.sort();
        assert_eq!(ns, sorted, "T4 walks the nodes in name order");
        let want: Vec<String> = ns.iter().map(|n| format!("m{}", &n[1..])).collect();
        assert_eq!(
            ms, want,
            "a successor joins the tail when its count falls to zero"
        );
    }

    /// The name order the walks use is `strcmp`, byte for byte: a shorter prefix first, and
    /// no collation.
    #[test]
    fn the_order_is_byte_order() {
        let mut g = graph_of(b"b a\nc d\nz h\n");
        let mut c = Collect::default();
        g.toposort(&mut c).expect("run");
        assert_eq!(names(&c.nodes), ["b", "c", "z", "a", "d", "h"]);
        // the names themselves are held in first-seen order, and the walk order is bytes
        let mut seen: Vec<String> = (0..g.nodes())
            .map(|k| String::from_utf8_lossy(g.name(k)).into_owned())
            .collect();
        seen.sort();
        assert_eq!(seen, ["a", "b", "c", "d", "h", "z"]);
    }

    /// Every relation of a node is freed when the node is printed, in the order GNU frees
    /// them: the newest relation first (`record_relation` prepends).
    #[test]
    fn successor_lists_run_newest_first() {
        let mut g = graph_of(b"r b\nr c\nr a\n");
        // walk r's list by hand: r is node 0 (first seen)
        let r = 0;
        let mut list = Vec::new();
        let mut p = g.top[r];
        while p != NIL {
            list.push(g.suc[p]);
            p = g.next[p];
        }
        assert_eq!(list, vec![3, 2, 1], "a, c, b in first-seen order reversed");
        let mut c = Collect::default();
        g.toposort(&mut c).expect("run");
        // and the freed successors join the queue in that same order
        assert_eq!(names(&c.nodes), ["r", "a", "c", "b"]);
    }
}

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// What a set pair becomes: a translation table, a delete set, a squeeze state, or the two
// chained. `run.rs` feeds them the stage's chunks.
//
// upstream: vendor/uutils-coreutils/src/uu/tr/src/operation.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`trait SymbolTranslator`, `ChainedSymbolTranslator`, `set_to_bitmap`, `DeleteOperation`,
// `TranslateOperation`, `SqueezeOperation`) and
// vendor/uutils-coreutils/src/uu/tr/src/tr.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`uumain`'s choice of operation).

use super::sets::{Sets, membership, translation_table};

/// Maps one input byte to an output byte, or drops it.
// upstream: src/uu/tr/src/operation.rs (`trait SymbolTranslator`), verbatim except for the
// `chain` combinator, which is not needed here (the chain is an enum variant, see
// [`Operation`]).
pub trait SymbolTranslator {
    fn translate(&mut self, current: u8) -> Option<u8>;
}

/// Two translators in sequence (upstream's `ChainedSymbolTranslator`, verbatim: it is what
/// `-ds` and `-s` with two sets are).
#[derive(Debug)]
pub struct ChainedSymbolTranslator<A, B> {
    stage_a: A,
    stage_b: B,
}

impl<A: SymbolTranslator, B: SymbolTranslator> SymbolTranslator for ChainedSymbolTranslator<A, B> {
    fn translate(&mut self, current: u8) -> Option<u8> {
        self.stage_a
            .translate(current)
            .and_then(|c| self.stage_b.translate(c))
    }
}

/// Delete every byte of SET1 (upstream's `DeleteOperation`, verbatim; the table is the
/// reference's `set_initialize`, tr.c:1663-1676 — a `bool[256]` built by walking the set).
#[derive(Debug)]
pub struct DeleteOperation {
    delete_table: [bool; 256],
}

impl DeleteOperation {
    /// `set_initialize (s1, complement, in_delete_set)` (tr.c:1792, tr.c:1805).
    pub fn new(sets: &Sets) -> Self {
        let mut delete_table = membership(&sets.set1);
        if sets.complement {
            // tr.c:1672-1674: `in_set[i] = !in_set[i]` for every byte.
            for b in delete_table.iter_mut() {
                *b = !*b;
            }
        }
        Self { delete_table }
    }
}

impl SymbolTranslator for DeleteOperation {
    fn translate(&mut self, current: u8) -> Option<u8> {
        // keep if not present in the delete set
        (!self.delete_table[usize::from(current)]).then_some(current)
    }
}

/// Translate SET1 to SET2: the `xlate[]` table of tr.c:1811-1877 (upstream's
/// `TranslateOperation`, which builds it by zipping two materialized `Vec<u8>` instead).
#[derive(Debug)]
pub struct TranslateOperation {
    translation_table: [u8; 256],
    identity: bool,
}

impl TranslateOperation {
    // tr.c:1811-1877 through `sets::translation_table`. Every case `validate` cannot have
    // left is already rejected, so building the table cannot fail — the reference's two
    // `affirm`s there (tr.c:1824, tr.c:1877) are assertions for exactly that reason.
    pub fn new(sets: &Sets) -> Self {
        let translation_table = translation_table(sets);
        let identity = translation_table
            .iter()
            .enumerate()
            .all(|(i, &v)| v == i as u8);
        Self {
            translation_table,
            identity,
        }
    }
}

impl SymbolTranslator for TranslateOperation {
    fn translate(&mut self, current: u8) -> Option<u8> {
        Some(self.translation_table[usize::from(current)])
    }
}

/// Squeeze runs of a byte of the set (upstream's `SqueezeOperation`, verbatim — including
/// its `previous` state, which spans the whole stream, not one chunk).
#[derive(Debug, Clone)]
pub struct SqueezeOperation {
    squeeze_table: [bool; 256],
    previous: Option<u8>,
}

impl SqueezeOperation {
    /// `set_initialize (s1, complement, in_squeeze_set)` (tr.c:1787) for one set, and
    /// `set_initialize (s2, false, in_squeeze_set)` (tr.c:1806, tr.c:1881) for the second
    /// one. Only SET1 is ever complemented.
    pub fn new(items: &[crate::upstream::sets::Sequence], complement: bool) -> Self {
        let mut squeeze_table = membership(items);
        if complement {
            for b in squeeze_table.iter_mut() {
                *b = !*b;
            }
        }
        Self {
            squeeze_table,
            previous: None,
        }
    }

    /// A whole chunk at a time, in the shape of the reference's `squeeze_filter`
    /// (tr.c:1508-1591): it looks for the next character in the squeeze set, then writes
    /// everything up to and including it as one block (`fwrite (&buf[begin], 1, out_len,
    /// stdout)`, tr.c:1572-1574), and only then walks the run of identical characters it
    /// squeezes. Its own comment (tr.c:1534-1544) explains why the search steps by two.
    /// A byte outside the set is always emitted, so here too a run of bytes none of which
    /// is in the set is copied in one step and only the bytes of the set are looked at one
    /// by one — the common shape of `-s`, one or a few characters in a stream of others.
    /// Measured on a 400 MiB base64 line: NOTES.md, "Bounded memory and streaming".
    fn run(&mut self, input: &[u8], out: &mut Vec<u8>) {
        let mut at = 0;
        while at < input.len() {
            let end = input[at..]
                .iter()
                .position(|&b| self.squeeze_table[usize::from(b)])
                .map_or(input.len(), |k| at + k);
            if end > at {
                out.extend_from_slice(&input[at..end]);
                self.previous = Some(input[end - 1]);
                at = end;
            }
            while at < input.len() && self.squeeze_table[usize::from(input[at])] {
                if let Some(c) = self.translate(input[at]) {
                    out.push(c);
                }
                at += 1;
            }
        }
    }
}

impl SymbolTranslator for SqueezeOperation {
    fn translate(&mut self, current: u8) -> Option<u8> {
        let next = if self.squeeze_table[usize::from(current)] {
            match self.previous {
                Some(v) if v == current => None,
                _ => Some(current),
            }
        } else {
            Some(current)
        };
        self.previous = Some(current);
        next
    }
}

/// The operation for these flags and sets.
///
// upstream: src/uu/tr/src/tr.rs (`uumain`'s `if delete_flag { … } else if squeeze_flag { … }`
// block), verbatim in shape; the four branches are the reference's too (tr.c:1786-1810) —
// `-d` is a delete, `-ds` is a delete chained with a squeeze of SET2, `-s` alone squeezes
// SET1, `-s` with two sets translates then squeezes SET2, and anything else translates.
// `chain` is the enum instead of a trait method, so the hot path matches on the shape once
// per chunk rather than once per byte.
#[derive(Debug)]
pub enum Operation {
    Delete(DeleteOperation),
    Translate(TranslateOperation),
    Squeeze(SqueezeOperation),
    DeleteThenSqueeze(ChainedSymbolTranslator<DeleteOperation, SqueezeOperation>),
    TranslateThenSqueeze(ChainedSymbolTranslator<TranslateOperation, SqueezeOperation>),
}

impl Operation {
    pub fn new(delete: bool, squeeze: bool, sets: &Sets) -> Operation {
        if delete {
            if squeeze {
                // tr.c:1806-1809: the delete set is SET1 (complemented if `-c`), the squeeze
                // set is SET2, never complemented.
                Operation::DeleteThenSqueeze(ChainedSymbolTranslator {
                    stage_a: DeleteOperation::new(sets),
                    stage_b: SqueezeOperation::new(&sets.set2, false),
                })
            } else {
                Operation::Delete(DeleteOperation::new(sets))
            }
        } else if squeeze && !sets.has_set2 {
            // tr.c:1786-1789: `-s` with one SET squeezes that set, complement included.
            Operation::Squeeze(SqueezeOperation::new(&sets.set1, sets.complement))
        } else if squeeze {
            Operation::TranslateThenSqueeze(ChainedSymbolTranslator {
                stage_a: TranslateOperation::new(sets),
                stage_b: SqueezeOperation::new(&sets.set2, false),
            })
        } else {
            Operation::Translate(TranslateOperation::new(sets))
        }
    }

    /// Apply the operation to one input chunk, appending the result to `out` (upstream's
    /// `translate_input` inner loop and `ChunkProcessor::process_chunk`, adapted: the caller
    /// owns the buffer and the chunk boundary is the stage's, not a 32 KiB read buffer).
    pub fn process(&mut self, input: &[u8], out: &mut Vec<u8>) {
        match self {
            // The two table-only shapes go through the whole chunk at once, as upstream's
            // `ChunkProcessor` does for them.
            Operation::Delete(op) => {
                out.extend(
                    input
                        .iter()
                        .copied()
                        .filter(|&b| !op.delete_table[usize::from(b)]),
                );
            }
            Operation::Translate(op) => {
                if op.identity {
                    out.extend_from_slice(input);
                } else {
                    let at = out.len();
                    out.extend_from_slice(input);
                    for b in &mut out[at..] {
                        *b = op.translation_table[usize::from(*b)];
                    }
                }
            }
            Operation::Squeeze(op) => op.run(input, out),
            Operation::DeleteThenSqueeze(op) => run_bytes(op, input, out),
            Operation::TranslateThenSqueeze(op) => run_bytes(op, input, out),
        }
    }
}

/// The stateful path: one byte at a time, keeping the translator's state across chunks
/// (upstream's `translate_input`, verbatim apart from the buffer ownership).
fn run_bytes<T: SymbolTranslator>(translator: &mut T, input: &[u8], out: &mut Vec<u8>) {
    for &byte in input {
        if let Some(translated) = translator.translate(byte) {
            out.push(translated);
        }
    }
}

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: reading is the
// stage's chunk iterator, writing is the stage's output port, and an error is returned to
// the caller instead of being printed followed by an exit. Every copied item carries its
// `// upstream:` marker; `applets/head/UPSTREAM.md` records the approach per function.

mod parse;
mod take;

pub use parse::{Obsolete, parse_obsolete};
pub use take::take_lines;
pub use take::{Chunks, TakeError, copy_all_but_n_bytes, copy_all_but_n_lines, take_bytes};

// upstream: src/uu/head/src/head.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (`Mode`).
// `Mode::from(&ArgMatches)` is not copied: the counts are read by the getopt replay in
// `args.rs`, which builds the same four cases (04 §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    FirstLines(u64),
    AllButLastLines(u64),
    FirstBytes(u64),
    AllButLastBytes(u64),
}

// upstream: src/uu/head/src/head.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`Default for Mode`): without `-c`/`-n`, the first 10 lines.
impl Default for Mode {
    fn default() -> Self {
        Self::FirstLines(10)
    }
}

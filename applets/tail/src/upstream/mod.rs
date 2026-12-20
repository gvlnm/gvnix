// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) and adapted to the gvnix contract: reading is the
// stage's chunk iterator, writing is the stage's output port, and an error is returned to
// the caller instead of being printed followed by an exit. Every copied item carries its
// `// upstream:` marker; `applets/tail/UPSTREAM.md` records the approach per function.

pub mod args;
pub mod chunks;
pub mod parse;

pub use args::Mode;

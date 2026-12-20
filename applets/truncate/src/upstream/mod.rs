// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT) `src/uu/truncate/src/truncate.rs` at the pinned
// commit and adapted to the gvnix contract: no `uucore`/`uu_*` dependency (04 §1), no
// `std::fs` and no diagnostics printing — the file is opened through `AuthFs` and every
// refusal is returned to `run.rs`, which prints GNU's line. Every copied item carries its
// `// upstream:` marker; `applets/truncate/UPSTREAM.md` records the approach per function
// and the places where the pinned upstream and GNU coreutils 9.4 disagree (GNU wins).

mod truncate;

pub use truncate::{CalcError, Mode, parse_size_arg};

// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69 (MIT) and adapted
// to the gvnix contract: reading is the core's authorized file handle, writing is the stage's
// output port, and an error is returned to the caller instead of printed followed by an
// exit. Every copied item carries its `// upstream:` marker; `applets/shuf/UPSTREAM.md`
// records the approach per function and lists what was not copied.

mod randread;
mod split;

pub use randread::RandomSourceAdapter;
pub use split::split_seps;

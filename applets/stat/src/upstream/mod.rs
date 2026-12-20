// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

//! Code copied from uutils (08 §1.1). Every item carries an `// upstream:` marker with
//! the file it came from; `gvnix:` marks a changed line or a deliberate deviation. The
//! approach per item — verbatim, I/O adapted, or fresh with its reason — is recorded in
//! `applets/stat/UPSTREAM.md`.

pub mod format;
pub mod mode;

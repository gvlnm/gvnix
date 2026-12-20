// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.
//
// Copied from uutils/coreutils (MIT), verbatim (08 §1.1 approach 1 — it is pure).
// The same copy lives in applets/realpath/src/upstream/relpath.rs, whose UPSTREAM.md
// records the approach; `ln` needs it too because GNU's `convert_abs_rel` (ln.c:123-151)
// is `relpath()` over two canonicalized names, which is what `realpath --relative-to`
// reaches by the same route.

// upstream: src/uucore/src/lib/features/fs.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// (`make_path_relative_to`, lines 766-788), verbatim except for the import line.
//
// It is uutils' port of GNU `src/relpath.c` (`relpath`, lines 87-133, with
// `path_common_prefix` at 29-58), and the two agree wherever both can be reached: the
// canonical paths here are absolute and never start with `//` on Linux
// (`DOUBLE_SLASH_IS_DISTINCT_ROOT` is false, lib/canonicalize.c:37-39), so GNU's
// `common_index` is never 0 and its character-wise scan cuts at the last common component
// boundary, which is what `components()` does. Measured for `ln -sr` itself:
// `ln -sr a d/e/l` stores `../../a` and `ln -sr ../s/a d/l` stores `../a`
// (tests/golden/text.yaml:ln-sr, ln-sr-nested). GNU's report for a relative name that
// does not fit its PATH_MAX buffer is not in this function; `run.rs` adds it
// (relpath.c:129-130) — see UPSTREAM.md.
use std::path::{Component, Path, PathBuf};

/// Converts absolute `path` to be relative to absolute `to` path.
pub fn make_path_relative_to<P1: AsRef<Path>, P2: AsRef<Path>>(path: P1, to: P2) -> PathBuf {
    let path = path.as_ref();
    let to = to.as_ref();
    let common_prefix_size = path
        .components()
        .zip(to.components())
        .take_while(|(first, second)| first == second)
        .count();
    let path_suffix = path
        .components()
        .skip(common_prefix_size)
        .map(Component::as_os_str);
    let mut components: Vec<_> = to
        .components()
        .skip(common_prefix_size)
        .map(|_| Component::ParentDir.as_os_str())
        .chain(path_suffix)
        .collect();
    if components.is_empty() {
        components.push(Component::CurDir.as_os_str());
    }
    components.iter().collect()
}

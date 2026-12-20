// Code copied from vendor/uutils-procps/src/uu/pgrep/src/process_matcher.rs@7d9faf8e9d47 (the
// pin in vendor/UPSTREAM.md): only the pure parts, with I/O and the pilot's out-of-scope
// fields removed. MIT (uutils procps); the copyright header is kept. Every changed line
// carries `// gvnix:`; the record of what was copied and how is UPSTREAM.md.

// This file is part of the uutils procps package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// Common process matcher logic shared by pgrep, pkill and pidwait

use std::collections::HashSet;
use std::hash::Hash;

use gvnix_applet_api::ProcInfo;

// upstream: vendor/uutils-procps/src/uu/pgrep/src/process_matcher.rs@7d9faf8e9d47f3bcedfed857d14cc4d63dc5b61c
// (`any_matches`), verbatim.
pub fn any_matches<T: Eq + Hash>(optional_ids: &Option<HashSet<T>>, id: T) -> bool {
    optional_ids.as_ref().is_none_or(|ids| ids.contains(&id))
}

/// Whether `pgrep` warns that a name pattern can never match (procps pgrep.c:808; the test
/// itself is `is_long_match`, pgrep.c:224-240): the pattern is longer than the kernel's 15-byte
/// `comm` and holds no `|` or `[`, so it can only be a plain string.
///
/// gvnix: procps's test, not upstream's. `find_matching_pids` measures `settings.regex` — the
/// pattern after `-i` lowercasing and `-x`'s `^…$` wrapping, which it undoes with
/// `trim_matches` — so it warns for a long pattern that contains `[` or `|` (procps keeps
/// quiet about those: they may well be a regex), and `trim_matches('^')` strips a pattern's
/// own leading `^` as if it were the wrapper. Procdiff keeps us on procps' rule: the cases
/// `long-bracket-pattern` and `long-caret-pattern` are exactly the patterns where upstream
/// would print the warning and procps, and so this applet, does not. See "Upstream bugs
/// found" in UPSTREAM.md.
pub fn is_long_match(pattern: &str) -> bool {
    let len = pattern.len();
    if len <= 15 {
        return false;
    }
    !pattern.contains('|') && !pattern.contains('[')
}

/// `-o`/`-n`: of the matches, the one that started earliest (`-o`) or latest (`-n`).
///
/// gvnix: procps's loop (pgrep.c:743-812) keeps one candidate as it reads the table: on an
/// equal start time the higher pid wins for `-n`, the lower for `-o`. The snapshot is in pid
/// order, so folding with that comparison gives the same row; upstream sorts the list twice
/// (`process_flag_o_n`) and copies rows, which this applet must not do. The start time is
/// `ProcInfo::start_ticks`, the unit procps compares (`PIDS_GETULL(STARTTIME)`).
pub fn process_flag_o_n(newest: bool, oldest: bool, pids: Vec<&ProcInfo>) -> Vec<&ProcInfo> {
    if !(oldest || newest) {
        return pids;
    }
    let best = if newest {
        pids.iter().copied().reduce(newer)
    } else {
        pids.iter().copied().reduce(older)
    };
    match best {
        Some(p) => vec![p],
        None => Vec::new(),
    }
}

fn newer<'a>(a: &'a ProcInfo, b: &'a ProcInfo) -> &'a ProcInfo {
    let later = b.start_ticks > a.start_ticks;
    let tie = b.start_ticks == a.start_ticks && b.pid > a.pid;
    if later || tie { b } else { a }
}

fn older<'a>(a: &'a ProcInfo, b: &'a ProcInfo) -> &'a ProcInfo {
    let earlier = b.start_ticks < a.start_ticks;
    let tie = b.start_ticks == a.start_ticks && b.pid < a.pid;
    if earlier || tie { b } else { a }
}

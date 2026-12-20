//! The G7 diamond test (05 §G7 item 7, 02 §2.4 rule 3, api-0.34): one source fanned out
//! to two of `paste`'s variadic ports (`in0`, `in1`). With spill edges a run must
//! always finish; with bounded edges it finishes *only* if the merge reads the two
//! ports in turn — never one input to its end before the other (04 §4). That is
//! exactly what this proves for a `paste - -` stage on a diamond.
//!
//! 4 MiB of 64-byte lines is far more than the 16-message bounded edges hold, so a
//! drain-first reader would fill one port and stop.

use applet_paste::Paste;
use gvnix_applet_api::testing::{DiamondEdges, run_diamond};
use std::time::Duration;

/// 65 536 lines of 64 bytes: 4 MiB, in order, so the two copies pair line for line.
fn data() -> Vec<u8> {
    let mut d = b"".to_vec();
    for i in 0..65_536 {
        d.extend(format!("{i:063}\n").as_bytes());
    }
    d
}

#[test]
fn diamond_reads_both_ports_in_turn() {
    let d = data();
    let first_line = &d[0..64];
    for edges in [DiamondEdges::Spill, DiamondEdges::Bounded] {
        let out = run_diamond::<Paste>(
            &["-", "-"],
            &d,
            &["in0", "in1"],
            edges,
            Duration::from_secs(60),
        );
        assert_eq!(
            out.code,
            0,
            "{edges:?}: stderr {}",
            String::from_utf8_lossy(&out.stderr),
        );
        // Every row is the same line of both ports, tab-joined: the first row pairs
        // line 0 of the source with itself.
        let mut want_first = b"".to_vec();
        want_first.extend(&first_line[..63]);
        want_first.extend(b"\t");
        want_first.extend(&first_line[..63]);
        want_first.extend(b"\n");
        assert!(
            out.stdout.starts_with(&want_first),
            "{edges:?}: the first row is not the first line of both ports",
        );
        // Nothing was dropped or duplicated: n rows, each both lines plus a tab.
        assert_eq!(out.stdout.len(), 2 * d.len());
    }
}

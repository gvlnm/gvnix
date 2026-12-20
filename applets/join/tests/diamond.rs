//! The G7 diamond test (05 §G7 item 7, 02 §2.4 rule 3, api-0.34): one source fanned out to
//! both of `join`'s input ports. With spill edges a run must always finish; with bounded
//! edges it finishes only if the merge reads the two ports in turn, which is what this
//! proves (04 §4: "never drain one input fully before reading the others" — the two
//! `join`-specific ways of failing that are `advance_seq` on one side only, and the
//! group buffering of spec card §7.2).
//!
//! The two ports are addressed by the `-` operands: the first is the stage input (`left`),
//! the second the port the core wired as `right`. 4 MiB of sorted lines is far more than
//! the bounded edges hold, and both sides are the same data, so every line pairs with
//! itself and the output must be byte-identical to the input.

use applet_join::Join;
use gvnix_applet_api::testing::{DiamondEdges, run_diamond};
use std::time::Duration;

/// 65 536 lines of 64 bytes: 4 MiB, in byte order.
fn data() -> Vec<u8> {
    let mut parts: Vec<String> = Vec::<String>::new();
    for i in 0..65_536 {
        parts.push(format!("{i:063}\n"));
    }
    parts.join("").into_bytes()
}

#[test]
fn diamond_reads_both_ports_in_turn() {
    let d = data();
    let n = d.len() / 64;
    for edges in [DiamondEdges::Spill, DiamondEdges::Bounded] {
        let out = run_diamond::<Join>(
            &["-", "-"],
            &d,
            &["left", "right"],
            edges,
            Duration::from_secs(60),
        );
        assert_eq!(
            out.code,
            0,
            "{edges:?}: stderr {s}",
            s = String::from_utf8_lossy(&out.stderr),
        );
        assert!(
            out.stdout.starts_with(&d[0..64]),
            "{edges:?}: the first line is not the first pair",
        );
        // Every input line pairs with its copy on the other port: the output is the input.
        assert_eq!(
            out.stdout.len(),
            d.len(),
            "{edges:?}: {n} lines must be joined once each",
        );
        assert_eq!(
            out.stdout, d,
            "{edges:?}: a joined line must be the line itself",
        );
    }
}

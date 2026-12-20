//! The G7 diamond test (05 §G7 item 7, 02 §2.4 rule 3, api-0.34): one source fanned out to
//! both of `comm`'s input ports. With spill edges a run must always finish; with bounded
//! edges it finishes *only* if the merge reads the two ports in turn, which is what this
//! proves (04 §4: "never drain one input fully before reading the others").
//!
//! The two ports are addressed by the `-` operands: the first is the stage input (`left`),
//! the second the port the core wired as `right`. 4 MiB of sorted lines is far more than the
//! 16-message bounded edges hold, so a drain-first reader would fill one and stop.

use applet_comm::Comm;
use gvnix_applet_api::testing::{DiamondEdges, run_diamond};
use std::time::Duration;

/// 65 536 lines of 64 bytes: 4 MiB, in byte order, so the two inputs pair line for line.
fn data() -> Vec<u8> {
    (0..65_536)
        .map(|i| format!("{i:063}\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn diamond_reads_both_ports_in_turn() {
    let d = data();
    let n = d.len() / 64;
    for edges in [DiamondEdges::Spill, DiamondEdges::Bounded] {
        let out = run_diamond::<Comm>(
            &["-", "-", "--total"],
            &d,
            &["left", "right"],
            edges,
            Duration::from_secs(60),
        );
        assert_eq!(
            out.code,
            0,
            "{edges:?}: stderr {}",
            String::from_utf8_lossy(&out.stderr)
        );
        // Every line was found in both inputs: column 3, twice indented.
        assert!(
            out.stdout
                .starts_with(b"\t\t0000000000000000000000000000000"),
            "{edges:?}: the first line is not column 3"
        );
        // The summary counts every line as shared, so nothing was dropped or left unread.
        let want = format!("0\t0\t{n}\ttotal\n");
        assert!(
            out.stdout.ends_with(want.as_bytes()),
            "{edges:?}: the summary is not {want:?}, output is {} bytes",
            out.stdout.len()
        );
        assert_eq!(
            out.stdout.len(),
            d.len() + 2 * n + want.len(),
            "{edges:?}: every input line must appear once, with two separators"
        );
    }
}

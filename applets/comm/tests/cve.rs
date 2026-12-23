//! docs/etc/cve1.md: regression tests for the uutils CVEs (job 384, for 0.1.1).
//!
//! CVE-2026-35347 — uutils comm pre-read its inputs and hung on endless input. A FIFO
//! cannot be a golden case's `files:` (neither side's harness materializes one), so the
//! FIFO half of the row lives here; the bounded `/dev/zero` half is the golden pipeline
//! case `cve-2026-35347-devzero-head-c-bounded` in tests/golden/pipeline.yaml, and the
//! generated `edge-operand-fifo` (xtask, G9) covers a FIFO as a bare operand.
//!
//! What must hold: comm reads the FIFO once and merges everything the writer fed it. A
//! pre-read that consumes the FIFO first (its bytes are then gone from the merge) or an
//! `lseek` (ESPIPE on a FIFO) fails this. It does not show that comm prints before the
//! writer closes: the output is looked at only after the run.

use applet_comm::Comm;
use gvnix_applet_api::testing::run;
use std::io::Write;
use std::thread;

#[test]
fn cve_2026_35347_fifo_read_line_by_line() {
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("comm-cve-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");

    let fifo = root.join("p");
    let ok = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        // No mkfifo on this system: nothing to test here (the generated edge case skips
        // itself the same way).
        let _ = std::fs::remove_dir_all(&root);
        return;
    }

    let y = root.join("y");
    std::fs::write(&y, b"a\nc\n").expect("write y");

    // The writer: opening for write blocks until comm opens the FIFO for read, which is
    // the moment a pre-reader would have to have reached already. It feeds two lines,
    // then closes: comm must merge "a\nb\n" against "a\nc\n" and print
    // "\t\ta\n" (a, in both), "b\n" (b, only in the FIFO), "\tc\n" (c, only in y).
    let fw = fifo.clone();
    let writer = thread::spawn(move || {
        let mut w = std::fs::OpenOptions::new()
            .write(true)
            .open(fw)
            .expect("open fifo");
        w.write_all(b"a\nb\n").expect("write fifo");
        w.flush().expect("flush fifo");
    });

    let o = run::<Comm>(&[fifo.to_str().unwrap(), y.to_str().unwrap()], b"");
    writer.join().expect("writer thread");

    assert_eq!(
        o.stdout,
        b"\t\ta\nb\n\tc\n",
        "stdout: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(o.code, 0, "exit: {}", String::from_utf8_lossy(&o.stderr));

    let _ = std::fs::remove_dir_all(&root);
}

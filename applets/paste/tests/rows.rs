//! The row path (G3, 04 §9.1): with `GVNIX_TEST_FORCE_ROWS=1` the stage emits rows and
//! the core renders them, instead of the applet writing its own bytes. One test in its
//! own binary: the hook is read once per process (`output.rs:615`).
//!
//! What is pinned here is the serial message order, which the row path can get wrong
//! on its own: the reference closes the operand's row — terminator included, `src/paste.c:398-399` —
//! before it reports the read error (401-410). The same order through the text fast
//! path is `run::tests::a_read_error_follows_the_terminator_written_for_its_operand`.

use gvnix_applet_api::prelude::OsString;
use gvnix_applet_api::{Registration, RunCtx, StageIo};
use std::io::Write;
use std::sync::{Arc, Mutex};

/// One buffer for both output ports: what `2>&1` does to a process's streams. The core
/// flushes the output port before an error line (04 §4), so a shared sink is the only
/// way an in-process run shows the order the two ports write in.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut v = self.0.lock().expect("poisoned");
        v.extend_from_slice(b);
        Ok(b.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_read_error_follows_the_terminator_written_for_its_operand() {
    // SAFETY: the only test of this binary, before anything reads the environment.
    unsafe { std::env::set_var("GVNIX_TEST_FORCE_ROWS", "1") };
    let root = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("paste-rows-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    std::fs::write(root.join("a"), b"a\nb\n").expect("write");
    std::fs::write(root.join("b"), b"q\n").expect("write");
    std::fs::create_dir(root.join("dir")).expect("mkdir");

    // One stage through the row path, its two ports in one buffer. Operands are named
    // relative to `root`: `RunCtx::new` roots `ctx.fs()` there, and the message quotes
    // the name back exactly as given.
    let merged = |args: &[&str]| -> (Vec<u8>, u8) {
        let buf = Shared(Arc::new(Mutex::new(Vec::<u8>::new())));
        let mut io = StageIo::new(
            Box::new(std::io::Cursor::new(Vec::<u8>::new())),
            Box::new(buf.clone()),
            Box::new(buf.clone()),
        );
        io.set_applet("paste");
        let mut ctx = RunCtx::new(
            root.clone(),
            std::collections::BTreeMap::new(),
            1_767_225_600_000_000_000,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let mut argv: Vec<OsString> = vec![OsString::from("paste")];
        argv.extend(args.iter().map(OsString::from));
        let code = Registration::new::<applet_paste::Paste>()
            .applet()
            .main(argv, &mut ctx, &mut io);
        (buf.0.lock().map(|v| v.clone()).unwrap_or_default(), code)
    };

    // Measured on the host (`paste -s dir 2>&1`, GNU 9.4): the blank row, then the
    // diagnostic; with a working operand on each side the failed row is closed first,
    // and the later operands follow the message.
    assert_eq!(
        merged(&["-s", "dir"]),
        (b"\npaste: dir: Is a directory\n".to_vec(), 1)
    );
    assert_eq!(
        merged(&["-s", "a", "dir", "b"]),
        (b"a\tb\n\npaste: dir: Is a directory\nq\n".to_vec(), 1)
    );
    assert_eq!(
        merged(&["-s", "dir", "dir"]),
        (
            b"\npaste: dir: Is a directory\n\npaste: dir: Is a directory\n".to_vec(),
            1,
        )
    );
    let _ = std::fs::remove_dir_all(&root);
}

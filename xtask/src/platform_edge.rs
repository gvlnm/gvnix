//! Edge cases that need Unix-specific setup (invalid-UTF-8 names, FIFOs).

use crate::golden::CaseResult;
use anyhow::Result;
use std::path::Path;

#[cfg(unix)]
pub fn special_cases(
    name: &str,
    bin: &Path,
    scratch: &Path,
    operands_are_sinks: bool,
) -> Result<Vec<CaseResult>> {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    let mut v = Vec::new();

    let dir = scratch.join("u-badname");
    std::fs::create_dir_all(&dir)?;
    let bad = std::ffi::OsStr::from_bytes(b"bad-\xff-name");
    std::fs::write(dir.join(bad), b"x\n")?;
    let mut job = crate::edge::job(&dir, name, Vec::new());
    // Pass the invalid-UTF-8 operand through a shell glob so argv carries the raw bytes.
    job.argv = vec![
        "sh".into(),
        "-c".into(),
        format!("exec \"$GVNIX_BIN\" {name} bad-*-name"),
    ];
    job.env
        .push(("GVNIX_BIN".into(), bin.display().to_string()));
    v.push(crate::edge::result_for(
        "edge-name-invalid-utf8",
        &crate::exec::run_host(&job, bin)?,
    ));

    let dir = scratch.join("u-fifo");
    std::fs::create_dir_all(&dir)?;
    let fifo = dir.join("fifo");
    let ok = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()?
        .success();
    if ok {
        // The other end of the FIFO, in a detached thread: a reader when the applet writes
        // its operands (`tee fifo`), a writer when it reads them (`cat fifo`). Each open
        // blocks until the applet opens its end; if the applet never does, the thread just
        // ends with the process.
        let f2 = fifo.clone();
        std::thread::spawn(move || {
            if operands_are_sinks {
                if let Ok(mut r) = std::fs::File::open(f2) {
                    let _ = std::io::copy(&mut r, &mut std::io::sink());
                }
            } else if let Ok(mut w) = std::fs::OpenOptions::new().write(true).open(f2) {
                let _ = w.write_all(b"from a fifo\n");
            }
        });
        let job = crate::edge::job(&dir, name, vec!["fifo".into()]);
        let out = crate::exec::run_host(&job, bin)?;
        // Unblock the thread if the applet never opened the FIFO. A writer waiting for a
        // reader is released by a non-blocking reader; a reader waiting for a writer by a
        // writer (which needs a reader present, so open one first).
        let _keep = std::fs::OpenOptions::new()
            .read(true)
            .custom_flags_nonblock()
            .open(&fifo);
        if operands_are_sinks {
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags_nonblock()
                .open(&fifo);
        }
        v.push(crate::edge::result_for("edge-operand-fifo", &out));
    }
    Ok(v)
}

#[cfg(unix)]
trait NonBlock {
    fn custom_flags_nonblock(&mut self) -> &mut Self;
}
#[cfg(unix)]
impl NonBlock for std::fs::OpenOptions {
    fn custom_flags_nonblock(&mut self) -> &mut Self {
        use std::os::unix::fs::OpenOptionsExt;
        self.custom_flags(0o4000) // O_NONBLOCK on Linux
    }
}

#[cfg(not(unix))]
pub fn special_cases(_: &str, _: &Path, _: &Path, _: bool) -> Result<Vec<CaseResult>> {
    Ok(Vec::new())
}

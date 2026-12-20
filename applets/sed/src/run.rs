//! `run()`: the script (compiled now if `-f` is used), then the input as one stream, or
//! file by file with `-s`, or file by file into temporary files renamed over the originals
//! with `-i` (GNU `execute.c` `open_next_file`/`output_file`).

use crate::args::SedArgs;
use crate::exec::{Reader, Runner, Settings};
use gvnix_applet_api::prelude::*;

fn lossy(p: &OsStr) -> String {
    p.to_string_lossy().into_owned() // lint: allow(lossy) messages
}

/// The `-i` backup name: SUFFIX appended, or with `*` in it every `*` replaced by the base
/// name (a `/` in it makes it a path of its own).
pub fn backup_name(file: &Path, suffix: &OsStr) -> PathBuf {
    let base = file.file_name().unwrap_or_default();
    let sb = suffix.as_encoded_bytes();
    if !sb.contains(&b'*') {
        let mut n = file.as_os_str().to_os_string();
        n.push(suffix);
        return PathBuf::from(n);
    }
    let mut out = OsString::new();
    for (k, part) in sb.split(|&c| c == b'*').enumerate() {
        if k > 0 {
            out.push(base);
        }
        out.push(crate::platform::os_from_bytes(part));
    }
    if sb.contains(&b'/') {
        PathBuf::from(out)
    } else {
        file.parent().unwrap_or(Path::new("")).join(out)
    }
}

pub fn run(a: &SedArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let program = match &a.program {
        Some(p) => p.clone(),
        None => {
            let mut open_err = None;
            let pieces = crate::args::pieces(&a.srcs, &mut |f: &OsStr| {
                let r = if f == "-" {
                    let mut v = Vec::new();
                    let mut chunks = io.input(0).chunks();
                    while let Some(Ok(c)) = chunks.next_chunk() {
                        v.extend_from_slice(c);
                    }
                    Ok(v)
                } else {
                    ctx.fs().open_read(Path::new(f)).and_then(|mut h| {
                        let mut v = Vec::new();
                        std::io::Read::read_to_end(&mut h, &mut v).map(|_| v)
                    })
                };
                r.map_err(|e| {
                    open_err = Some(format!(
                        "couldn't open file {}: {}",
                        lossy(f),
                        error_text(&e)
                    ));
                    String::new()
                })
            });
            let pieces = match pieces {
                Ok(p) => p,
                Err(_) => {
                    // GNU: `couldn't open file` is a panic, status 4
                    let _ = io.err_record(ErrRecord::new("sed", open_err.unwrap_or_default()));
                    return Ok(Status::code(4));
                }
            };
            match crate::compile::compile(&pieces, crate::args::opts(a)) {
                Ok(p) => p,
                Err(m) => {
                    if m == crate::compile::UNSUPPORTED_E {
                        let msg = "option 'e' is not supported by gvnix yet";
                        let _ = io.err_record(ErrRecord::new("sed", msg));
                        return Ok(Status::code(1));
                    }
                    let (msg, code) = crate::compile::split_error(&m);
                    let _ = io.err_record(ErrRecord::new("sed", msg));
                    return Ok(Status::code(code));
                }
            }
        }
    };
    let settings = Settings {
        quiet: a.quiet,
        separate: a.separate,
        in_place: a.in_place.clone(),
        term: if a.null_data { 0 } else { b'\n' },
        line_len: a.line_len,
        posix: a.posix || ctx.env("POSIXLY_CORRECT").is_some(),
        unbuffered: a.unbuffered,
    };
    let term = settings.term;
    let mut r = Runner::new(&program, &settings, ctx, a.utf8);
    if let Err(code) = r.open_outputs(io) {
        return Ok(Status::code(code));
    }
    let mut files = a.files.clone();
    if a.in_place.is_some() {
        if files.is_empty() {
            let _ = io.err_record(ErrRecord::new("sed", "no input files"));
            return Ok(Status::code(4));
        }
        // GNU checks each file as it reaches it; the ones it cannot edit are skipped
        files.retain(|f| match editable(ctx, f) {
            Ok(()) => true,
            Err((msg, code)) => {
                let _ = io.err_record(ErrRecord::new("sed", msg));
                r.status = r.status.max(code);
                false
            }
        });
    }
    if a.in_place.is_none() || !files.is_empty() {
        let ops = io.open_operands(ctx, &files);
        let mut rd = Reader::new(Box::new(ops), term);
        r.run(&mut rd, io);
        r.finish(&rd, io);
    }
    if let Some(m) = r.fatal.take() {
        let _ = io.err_record(ErrRecord::new("sed", m));
        r.close_outputs(io);
        return Ok(Status::code(1));
    }
    r.close_outputs(io);
    let code = match r.quit {
        Some(c) if c != 0 => c.clamp(0, 255) as u8,
        _ => r.status,
    };
    Ok(Status::code(code))
}

/// Whether `-i` can edit `f`: GNU's message and status when not.
fn editable(ctx: &RunCtx, f: &OsStr) -> Result<(), (String, u8)> {
    if f.is_empty() {
        return Err(("can't read : No such file or directory".into(), 2));
    }
    if f == "-" {
        return Err(("couldn't edit -: not a regular file".into(), 4));
    }
    match ctx.fs().metadata(Path::new(f), true) {
        Err(e) => Err((format!("can't read {}: {}", lossy(f), error_text(&e)), 2)),
        Ok(m) if m.kind != FileKind::File => {
            Err((format!("couldn't edit {}: not a regular file", lossy(f)), 4))
        }
        Ok(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_names() {
        assert_eq!(
            backup_name(Path::new("d/f"), OsStr::new(".bak")),
            Path::new("d/f.bak")
        );
        assert_eq!(
            backup_name(Path::new("d/f"), OsStr::new("old_*")),
            Path::new("d/old_f")
        );
        assert_eq!(
            backup_name(Path::new("d/f"), OsStr::new("bak/*")),
            Path::new("bak/f")
        );
        assert_eq!(
            backup_name(Path::new("f"), OsStr::new("*.orig")),
            Path::new("f.orig")
        );
    }
}

//! The modes.

use super::args::{Mode, TarArgs, usage_text};
use super::list::values;
use super::names::{Cuts, strip, transformed};
use super::reader::Kind;
use super::work::{Halt, Run, Wanted};
use super::{create, extract};
use gvnix_applet_api::prelude::*;
use std::time::Instant;

pub fn run(a: &TarArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if a.usage {
        let _ = io.out().bytes(usage_text().as_bytes());
        return Ok(Status::OK);
    }
    // an unfinished file is removed before the end
    ctx.catch_end_signals()?;
    let mut run = Run::new(a, ctx, io);
    let start = Instant::now();
    let r = match a.mode {
        Mode::Create if a.is_stdio() && !a.file_given && a.stdout_tty => {
            Err(run.fatal("Refusing to write archive contents to terminal (missing -f option?)"))
        }
        Mode::List | Mode::Extract if a.is_stdio() && !a.file_given && a.stdin_tty => {
            Err(run.fatal("Refusing to read archive contents from terminal (missing -f option?)"))
        }
        Mode::List => list(&mut run, start),
        Mode::Extract => extract::extract(&mut run, start),
        Mode::Create => create::create(&mut run, start),
        Mode::Append | Mode::Update => create::append(&mut run, start),
    };
    Ok(run.status(r))
}

fn list(run: &mut Run<'_>, start: Instant) -> Result<(), Halt> {
    let mut wanted = Wanted::read(run)?;
    let mut cuts = Cuts::default();
    let a = run.a;
    run.with_archive(|run, r| {
        loop {
            run.alive()?;
            let m = r.next_member();
            run.notes(&mut r.notes);
            let Some(m) = m.map_err(|e| run.broken(e))? else {
                break;
            };
            let label = matches!(m.kind, Kind::Volume | Kind::Continued);
            if wanted.takes(m.path()).is_none() && !label {
                continue;
            }
            let mut link: &[u8] = &m.link;
            let (shown, say) = transformed(&m.name, a.absolute || label, a.strip, &mut cuts);
            say.into_iter().for_each(|t| run.warn("", t));
            if m.kind == Kind::Hardlink {
                if !a.absolute {
                    let (l, say) = cuts.safe(link, true);
                    say.into_iter().for_each(|t| run.warn("", t));
                    link = l;
                }
                link = strip(link, a.strip);
            }
            let name: &[u8] = if a.show_transformed && !label {
                &shown
            } else {
                &m.name
            };
            let out = run.io.out();
            let schema = out.schema().clone();
            let mut row = out.row();
            for (id, v) in values(&a.file, &m, name, link) {
                if schema.is_present(id) {
                    row = row.set(id, v);
                }
            }
            if row.emit() == Flow::Stop {
                return Err(Halt::Closed);
            }
        }
        let n = run.records(r.position());
        wanted.report(run);
        run.totals("read", n, start);
        Ok(())
    })
}

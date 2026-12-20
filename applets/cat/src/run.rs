use crate::upstream::{OutputState, render_lines};
use gvnix_applet_api::prelude::*;

/// `cat`: copy each operand to the output, rendering `-n/-b/-s/-v/-E/-T` like GNU. Line
/// numbers and squeezing continue across files; errors are reported as they happen and
/// the next operand is processed (GNU behaviour).
pub fn run(
    a: &crate::args::CatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    let fast = a.opts.can_print_fast();
    let mut state = OutputState::new();
    let mut buf: Vec<u8> = Vec::with_capacity(160 * 1024);
    let out_id = io.out().target_meta().and_then(|m| m.identity());
    for op in io.open_operands(ctx, &a.operands) {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let mut op = match op {
            Ok(o) => o,
            Err(e) => {
                let _ = io.soft_error(e.path(), e.io());
                continue;
            }
        };
        // GNU (and upstream `is_safe_overwrite`): copying a nonempty file onto itself is
        // refused when the output is ahead of the input (we read operands from offset 0)
        // or appends.
        if let Some(m) = op.input.meta()
            && m.kind == FileKind::File
            && m.size > 0
            && out_id.is_some()
            && m.identity() == out_id
            && io
                .out()
                .target_position()
                .is_none_or(|(pos, append)| append || pos > 0)
        {
            let msg = format!("{}: input file is output file", quote_path(op.path()));
            let _ = io.err_record(ErrRecord::new("cat", msg).path(op.path()));
            continue;
        }
        let mut chunks = op.input.chunks();
        while let Some(chunk) = chunks.next_chunk() {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    let _ = io.soft_error(Path::new(&op.name), &e);
                    break;
                }
            };
            let flow = if fast {
                io.out().bytes(chunk)
            } else {
                buf.clear();
                render_lines(chunk, &mut buf, &a.opts, &mut state)?;
                io.out().bytes(&buf)
            };
            // Flush before the next read may block (a pipe or terminal), as GNU does.
            if flow == Flow::Stop || io.out().flush() == Flow::Stop {
                return Ok(Status::OK);
            }
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
    }
    if state.skipped_carriage_return {
        let _ = io.out().bytes(b"\r");
    }
    Ok(io.status())
}

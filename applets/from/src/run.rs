use gvnix_applet_api::prelude::*;

/// Copies FILEs (or stdin) in order, unchanged; the core decodes the bytes with FORMAT
/// (`output_format`, 04 §8). A file that cannot be read is reported and skipped, as `cat`.
pub fn run(
    a: &crate::args::FromArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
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
        let mut chunks = op.input.chunks();
        while let Some(chunk) = chunks.next_chunk() {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    let _ = io.soft_error(Path::new(&op.name), &e);
                    break;
                }
            };
            // the decoder reads as it arrives (`tail -f app.jsonl | from jsonl`)
            if io.out().bytes(chunk) == Flow::Stop || io.out().flush() == Flow::Stop {
                return Ok(io.status());
            }
            if ctx.cancelled() {
                return Ok(Status::cancelled());
            }
        }
    }
    Ok(io.status())
}

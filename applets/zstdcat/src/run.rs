use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::ZstdcatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_compress::zstd::run(&crate::args::PROGRAM, a, ctx, io)
}

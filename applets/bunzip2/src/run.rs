use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::Bunzip2Args,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_compress::bzip2::run(&crate::args::PROGRAM, a, ctx, io)
}

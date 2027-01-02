use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::XzcatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_compress::xz::run(&crate::args::PROGRAM, a, ctx, io)
}

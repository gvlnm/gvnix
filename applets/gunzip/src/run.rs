use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::GunzipArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_compress::gzip::run(&crate::args::PROGRAM, a, ctx, io)
}

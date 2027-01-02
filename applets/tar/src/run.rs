use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::TarArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_archive::tar::run(a, ctx, io)
}

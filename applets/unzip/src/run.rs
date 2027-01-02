use gvnix_applet_api::prelude::*;

pub fn run(
    a: &crate::args::UnzipArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    gvnix_archive::zip::unzip(a, ctx, io)
}

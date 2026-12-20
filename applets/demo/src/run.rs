use gvnix_applet_api::prelude::*;

pub fn run(
    _: &crate::args::DemoArgs,
    _: &mut RunCtx,
    io: &mut StageIo,
) -> Result<Status, RunError> {
    Ok(io.status())
}

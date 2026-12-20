use gvnix_applet_api::prelude::*;

// In-scope flags (spec card §2). Start `command()` from upstream `uu_app()` (08 §1.1):
//   ARG… — operands; ignored (GNU `true` ignores them too)

#[derive(Clone, Debug)]
pub struct DemoArgs {
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    clap::Command::new("demo").infer_long_args(true).arg(
        Arg::new("operands")
            .num_args(0..)
            .value_parser(value_parser!(OsString)),
    )
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<DemoArgs, UsageError> {
    Ok(DemoArgs {
        operands: m
            .get_many::<OsString>("operands")
            .map(|v| v.cloned().collect())
            .unwrap_or_default(),
    })
}

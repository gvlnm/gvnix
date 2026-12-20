use gvnix_applet_api::prelude::*;

/// The environment entry an operand names (spec card §6).
///
/// Linux: `getenv(3)` compares the bytes of the name, exactly — `./a` and `./A` are two
/// variables. Measured in the reference image: `printenv FOO` does not answer for `foo`.
/// gvnix's session environment is a map keyed by the name's bytes, so a lookup by name is
/// already that comparison; this is the same walk over it, for all three platforms and for
/// a name that is not valid UTF-8 (`RunCtx::env` takes a `&str`).
pub fn env_entry<'a>(
    mut env: impl Iterator<Item = (&'a OsStr, &'a OsStr)>,
    name: &OsStr,
) -> Option<&'a OsStr> {
    env.find(|(k, _)| *k == name).map(|(_, v)| v)
}

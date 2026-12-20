use gvnix_applet_api::prelude::*;

/// Not the pilot (spec card §6): the Windows environment is case-insensitive, so `FOO` and
/// `foo` are one variable and `printenv FOO` finds what the environment holds as `foo`. The
/// fold is the ASCII one — a name outside ASCII is compared by its bytes, which is the
/// conservative direction (it answers for the name as given, never for a different one).
/// NOTES.md, "Windows: names fold case".
pub fn env_entry<'a>(
    mut env: impl Iterator<Item = (&'a OsStr, &'a OsStr)>,
    name: &OsStr,
) -> Option<&'a OsStr> {
    let want = name.as_encoded_bytes();
    env.find(|(k, _)| k.as_encoded_bytes().eq_ignore_ascii_case(want))
        .map(|(_, v)| v)
}

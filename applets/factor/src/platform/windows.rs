use gvnix_applet_api::quote_arg;

/// Off unix the portable form is the name `NumError` already escaped (04 §6
/// lives in the platform module, job 241): `quote_arg` escapes it once more,
/// the way `run.rs`'s `quote_token` documented.
pub fn quote_token_bytes(tok: &[u8], name: &str) -> String {
    let _ = tok;
    quote_arg(name)
}

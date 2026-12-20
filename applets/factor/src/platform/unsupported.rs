use gvnix_applet_api::quote_arg;

/// As `platform/windows.rs`: the `NumError`-escaped name is the portable form.
pub fn quote_token_bytes(tok: &[u8], name: &str) -> String {
    let _ = tok;
    quote_arg(name)
}

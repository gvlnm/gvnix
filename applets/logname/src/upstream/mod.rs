// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// `logname` has nothing to copy: upstream's whole program
// (`src/uu/logname/src/logname.rs`, ~40 lines) is `uu_app()` plus `get_userlogin()`
// (`libc::getlogin`), and gvnix's replacements for both are the core's. The option table,
// adapted item by item with its `// upstream:` marker, is `src/args.rs::command`; the
// look-up is `RunCtx::login_uid` + `RunCtx::passwd_by_uid` in `src/run.rs` (spec card
// §6), the pair the test hooks `GVNIX_TEST_LOGINUID`/`GVNIX_TEST_PASSWD` reach, where
// upstream calls `libc::getlogin()` directly, which no hook can see. `UPSTREAM.md`
// records the mapping item by item.
pub fn _none() {}

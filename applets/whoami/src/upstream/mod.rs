// Code copied from vendor/uutils-* goes in this directory (08 §1.1): keep the MIT
// header and add `// upstream: <path>@<commit>` markers to every copied item.
//
// `whoami` has nothing to copy: upstream's whole program (`src/uu/whoami/src/whoami.rs`,
// ~20 lines) is `uu_app()` plus `platform::get_username()`, and gvnix's replacements for
// both are the core's. The option table, adapted item by item with its `// upstream:`
// marker, is `src/args.rs::command`; the look-up is `RunCtx::process_ids` +
// `RunCtx::passwd_by_uid` in `src/run.rs` (spec card §6), the pair the test hooks
// `GVNIX_TEST_IDS`/`GVNIX_TEST_PASSWD` reach, where upstream calls `geteuid()` and
// `uucore::entries::uid2usr()` directly. `UPSTREAM.md` records the mapping item by item.

//! The static release binary (xtask `static_linux`) links with `--wrap` for these two, so
//! the C start-up's `frame_dummy` calls the no-ops below and not libgcc's. libgcc (GCC 12+)
//! registers the whole `.eh_frame` eagerly there: `classify_object_over_fdes` walks every
//! FDE of a 15 MB binary before `main`, about 12% of a short run's time and its page faults.
//! Unwinding does not need the registration: `_Unwind_Find_FDE` falls back to
//! `dl_iterate_phdr` and the binary's `PT_GNU_EH_FRAME` index (`.eh_frame_hdr`), which
//! static glibc supports. They live in the library, not `main.rs`, so every binary built on
//! `gvnix_cli::main` has them (xtask's `gvnix-dev` too). Builds without the flags never call
//! them.

#[unsafe(no_mangle)]
pub extern "C" fn __wrap___register_frame_info(_begin: *const u8, _object: *mut u8) {}

#[unsafe(no_mangle)]
pub extern "C" fn __wrap___deregister_frame_info(_begin: *const u8) -> *mut u8 {
    std::ptr::null_mut()
}

cfg_if::cfg_if! {
    if #[cfg(target_os = "linux")]      { mod linux;       pub use linux::*; }
    else if #[cfg(unix)]                { mod unix;        pub use unix::*; }
    else if #[cfg(windows)]             { mod windows;     pub use windows::*; }
    else                                { mod unsupported; pub use unsupported::*; }
}

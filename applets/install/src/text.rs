use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::{INSTALL, action};

/// `install`'s GNU rendering of one row (04 §9). Everything here is `printf` to **stdout**,
/// not a `prog_fprintf`, with two exceptions that carry the program name literally:
///
/// * the `-v` copy pair `'<src>' -> '<dst>'` (measured: `install -v a b`), with the
///   `(backup: '<bak>')` suffix when an existing destination was renamed away first
///   (measured: `install -v -b a b` prints `'a' -> 'b' (backup: 'b~')` and never a
///   `removed` line).
///
/// The `--debug` line `copy offload: <yes|unknown>, reflink: unsupported, sparse detection:
/// no` is **not** rendered here: its first value depends on the source's size (an empty
/// source never enters the offload loop, so GNU reports `unknown`), which only the runner
/// knows, so `run.rs` writes it right after the copy pair instead.
///
/// The other rows carry the `install: ` prefix in GNU's output but are still stdout lines:
/// `install: creating directory '<p>'` (measured, for `-d` and `-D` alike) and the bare
/// `removed '<p>'` (measured, for an existing destination replaced without a backup). The
/// `backup` row itself renders as nothing: its name is folded into the next copy pair.
pub struct InstallText {
    /// The backup name of the row before this one, waiting for the copy pair.
    pending_backup: Option<Vec<u8>>,
}

impl InstallText {
    pub fn new() -> Self {
        Self {
            pending_backup: None,
        }
    }

    /// One name the way GNU quotes it in `-v` lines: `quoteaf`
    /// (shell-escape-**always**, straight quotes).
    fn q(name: &[u8]) -> String {
        quote_name(
            crate::platform::path_from_bytes(name).as_os_str(),
            QuoteStyle::ShellEscapeAlways,
        )
    }
}

impl TextFormatter for InstallText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let (src, dst, what) = match r.get(INSTALL::DEST).as_bytes() {
            Some(d) => (
                r.get(INSTALL::SOURCE).as_bytes().unwrap_or_default(),
                d,
                r.get(INSTALL::ACTION).as_str().unwrap_or(""),
            ),
            _ => return Ok(()),
        };
        match what {
            // The backup row is folded into the next copy pair (GNU's shape); on its own
            // it prints nothing.
            action::BACKUP => {
                self.pending_backup = Some(dst.to_vec());
                Ok(())
            }
            action::MKDIR => {
                let line = format!(
                    "{}: creating directory {}\n",
                    crate::Install::META.name,
                    Self::q(dst)
                );
                w.write_all(line.as_bytes())
            }
            action::REMOVED => {
                let line = format!("removed {}\n", Self::q(dst));
                w.write_all(line.as_bytes())
            }
            _ => {
                let mut line = format!("{} -> {}", Self::q(src), Self::q(dst));
                if let Some(bak) = self.pending_backup.take() {
                    line.push_str(&format!(" (backup: {})", Self::q(&bak)));
                }
                line.push('\n');
                w.write_all(line.as_bytes())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy pair is GNU's, quoting both names with `quoteaf` (shell-escape-always),
    /// measured against the reference.
    #[test]
    fn the_copy_pair_is_gnus() {
        assert_eq!(InstallText::q(b"a"), "'a'");
        assert_eq!(InstallText::q(b"a b"), "'a b'");
        assert_eq!(InstallText::q(b"we'ird"), "\"we'ird\"");
        assert_eq!(InstallText::q(b"nl\nname"), "'nl'$'\\n''name'");
    }
}

use gvnix_applet_api::prelude::*;
use std::io;

use crate::schema::CHMOD;

/// `chmod`'s GNU rendering of one processed file (04 §9): what `describe_change` prints
/// (`src/chmod.c:151-199`), byte for byte, from the row's four fields.
///
/// The five `change_status` values GNU has (`chmod.c:44-53`) are carried by the row as
/// documented in `src/schema.rs`: (`old_mode`, `new_mode`) are null exactly when no
/// `chmod` was attempted on that file, and `changed` is null exactly when the attempt
/// failed or its result is unknown.
pub struct ChmodText;

impl ChmodText {
    /// `quoteaf`: shell-escape, always quoted (as `mkdir`'s announce line).
    fn quoted(path: &[u8]) -> String {
        let p = crate::platform::path_from_bytes(path);
        quote_name(p.as_os_str(), QuoteStyle::ShellEscapeAlways)
    }

    /// `%04lo (%s)`: the octal bits and the nine permission characters.
    fn mode(mode: u32) -> String {
        format!(
            "{mode:04o} ({})",
            // The nine characters are ASCII by construction.
            String::from_utf8(crate::upstream::display_permissions_unix(mode)).unwrap_or_default()
        )
    }

    /// The whole line for one file's state, as `describe_change` chooses its format from
    /// `ch->status`.
    pub fn line(path: &[u8], old: Option<u32>, new: Option<u32>, changed: Option<bool>) -> Vec<u8> {
        let q = Self::quoted(path);
        let text = match (old, new, changed) {
            // CH_NO_STAT: the stat failed, so nothing is known about the file.
            (None, None, None) => format!("{q} could not be accessed\n"),
            // CH_NOT_APPLIED: a symbolic link met while walking, left alone.
            (None, None, Some(false)) => {
                format!("neither symbolic link {q} nor referent has been changed\n")
            }
            // CH_SUCCEEDED
            (Some(o), Some(n), Some(true)) => {
                format!(
                    "mode of {q} changed from {} to {}\n",
                    Self::mode(o),
                    Self::mode(n)
                )
            }
            // CH_FAILED
            (Some(o), Some(n), None) => format!(
                "failed to change mode of {q} from {} to {}\n",
                Self::mode(o),
                Self::mode(n)
            ),
            // CH_NO_CHANGE_REQUESTED
            (Some(o), _, Some(false)) => format!("mode of {q} retained as {}\n", Self::mode(o)),
            // A projection (`--select path`) leaves the other fields out; they read as
            // the null they are not, so the line describes what the row carries.
            (_, _, Some(true)) => format!("mode of {q} changed\n"),
            (_, _, Some(false)) => format!("mode of {q} retained\n"),
            (_, _, None) => format!("{q} could not be accessed\n"),
        };
        text.into_bytes()
    }
}

/// A `Mode` field as bits: `None` for `Null`, and for `Absent` as well — a projected
/// row says nothing about the modes, which is what `Null` means here.
fn mode_of(r: &RowRef<'_>, id: FieldId) -> Option<u32> {
    match r.get(id) {
        Value::U64(v) => u32::try_from(v & 0o7777).ok(),
        _ => None,
    }
}

/// `changed` as a tri-state: `Some(b)`, or `None` for `Null`/`Absent`.
fn changed_of(r: &RowRef<'_>) -> Option<bool> {
    match r.get(CHMOD::CHANGED) {
        Value::Bool(b) => Some(*b),
        _ => None,
    }
}

impl TextFormatter for ChmodText {
    fn row(&mut self, r: &RowRef<'_>, w: &mut TextWriter<'_>) -> io::Result<()> {
        let path = match r.get(CHMOD::PATH) {
            Value::Absent | Value::Null => return Ok(()),
            v => v.as_bytes().unwrap_or_default().to_vec(),
        };
        w.write_all(&ChmodText::line(
            &path,
            mode_of(r, CHMOD::OLD_MODE),
            mode_of(r, CHMOD::NEW_MODE),
            changed_of(r),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(path: &str, old: Option<u32>, new: Option<u32>, changed: Option<bool>) -> String {
        String::from_utf8(ChmodText::line(path.as_bytes(), old, new, changed)).expect("utf-8")
    }

    /// The five `describe_change` formats, each against `cargo xtask gnu-run chmod`.
    #[test]
    fn the_five_formats() {
        assert_eq!(
            line("f", Some(0o644), Some(0o755), Some(true)),
            "mode of 'f' changed from 0644 (rw-r--r--) to 0755 (rwxr-xr-x)\n"
        );
        assert_eq!(
            line("f", Some(0o755), Some(0o755), Some(false)),
            "mode of 'f' retained as 0755 (rwxr-xr-x)\n"
        );
        assert_eq!(
            line("f", Some(0o000), Some(0o1500), None),
            "failed to change mode of 'f' from 0000 (---------) to 1500 (r-x-----T)\n"
        );
        assert_eq!(
            line("l", None, None, Some(false)),
            "neither symbolic link 'l' nor referent has been changed\n"
        );
        assert_eq!(line("dn", None, None, None), "'dn' could not be accessed\n");
    }

    /// GNU quotes these lines with `quoteaf` (always quoted); the octal field is
    /// `%04lo`, so a mode with special bits shows all four digits.
    #[test]
    fn quoting_and_numbers_are_gnus() {
        assert_eq!(
            line("we'ird/x y", Some(0o644), Some(0o755), Some(true)),
            "mode of \"we'ird/x y\" changed from 0644 (rw-r--r--) to 0755 (rwxr-xr-x)\n"
        );
        assert_eq!(
            line("a\nb", Some(0o644), Some(0o644), Some(false)),
            "mode of 'a'$'\\n''b' retained as 0644 (rw-r--r--)\n"
        );
        assert_eq!(
            line("", None, None, None),
            "'' could not be accessed\n",
            "measured: `chmod -v 755 \"\"`"
        );
        assert_eq!(
            line("s", Some(0o644), Some(0o4755), Some(true)),
            "mode of 's' changed from 0644 (rw-r--r--) to 4755 (rwsr-xr-x)\n"
        );
        assert_eq!(
            line("d", Some(0o2755), Some(0o2755), Some(false)),
            "mode of 'd' retained as 2755 (rwxr-sr-x)\n"
        );
    }

    /// A projected row (`--select path`) prints the same shapes from what the row
    /// carries: with the mode fields absent, `changed` alone says changed or retained.
    #[test]
    fn a_row_without_the_mode_fields() {
        assert_eq!(line("f", None, None, Some(true)), "mode of 'f' changed\n");
        // `changed: false` with no mode fields is the wording of a row that also says
        // nothing was applied to it, which is what a projection leaves.
        assert_eq!(
            line("f", None, None, Some(false)),
            "neither symbolic link 'f' nor referent has been changed\n"
        );
        assert_eq!(line("f", None, None, None), "'f' could not be accessed\n");
    }
}

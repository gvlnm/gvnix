//! Terminal input utilities

use crate::{error, interfaces};
use std::collections::HashMap;
use std::sync::LazyLock;

// gvnix patch 2 (PATCHES.md): a fixed table of the xterm/VT key sequences instead of the
// `terminfo` crate's database lookup (WTFPL, outside gvnix's license list, 03 §2). Both the
// CSI (`ESC [`) and SS3 (`ESC O`) forms terminals send, and the `~` forms of the
// Linux console, rxvt and screen/tmux.
fn build_terminfo_key_map() -> HashMap<Vec<u8>, interfaces::Key> {
    use interfaces::Key;
    let table: &[(&[u8], Key)] = &[
        (b"\x1bOP", Key::F(1)),
        (b"\x1bOQ", Key::F(2)),
        (b"\x1bOR", Key::F(3)),
        (b"\x1bOS", Key::F(4)),
        (b"\x1b[11~", Key::F(1)),
        (b"\x1b[12~", Key::F(2)),
        (b"\x1b[13~", Key::F(3)),
        (b"\x1b[14~", Key::F(4)),
        (b"\x1b[15~", Key::F(5)),
        (b"\x1b[17~", Key::F(6)),
        (b"\x1b[18~", Key::F(7)),
        (b"\x1b[19~", Key::F(8)),
        (b"\x1b[20~", Key::F(9)),
        (b"\x1b[21~", Key::F(10)),
        (b"\x1b[23~", Key::F(11)),
        (b"\x1b[24~", Key::F(12)),
        (b"\x7f", Key::Backspace),
        (b"\x08", Key::Backspace),
        (b"\x1bOM", Key::Enter),
        (b"\x1b[A", Key::Up),
        (b"\x1b[B", Key::Down),
        (b"\x1b[C", Key::Right),
        (b"\x1b[D", Key::Left),
        (b"\x1bOA", Key::Up),
        (b"\x1bOB", Key::Down),
        (b"\x1bOC", Key::Right),
        (b"\x1bOD", Key::Left),
        (b"\x1b[H", Key::Home),
        (b"\x1bOH", Key::Home),
        (b"\x1b[1~", Key::Home),
        (b"\x1b[7~", Key::Home),
        (b"\x1b[F", Key::End),
        (b"\x1bOF", Key::End),
        (b"\x1b[4~", Key::End),
        (b"\x1b[8~", Key::End),
        (b"\x1b[5~", Key::PageUp),
        (b"\x1b[6~", Key::PageDown),
        (b"\x1b[Z", Key::BackTab),
    ];
    table.iter().map(|(k, v)| (k.to_vec(), v.clone())).collect()
}

pub(crate) static TERMINFO_KEY_MAP: LazyLock<HashMap<Vec<u8>, interfaces::Key>> =
    LazyLock::new(build_terminfo_key_map);

/// Translates a key code (byte sequence) into a `Key` enum value. Returns `None`
/// if the key code is not recognized.
///
/// # Arguments
///
/// * `key_code`: The byte sequence representing the key code.
pub fn try_get_key_from_key_code(key_code: &[u8]) -> Option<interfaces::Key> {
    if let Some(key) = TERMINFO_KEY_MAP.get(key_code) {
        Some(key.clone())
    } else if key_code.len() == 1 && !key_code[0].is_ascii_control() {
        Some(interfaces::Key::Character(key_code[0] as char))
    } else {
        None
    }
}

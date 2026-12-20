//! Ported upstream code (docs/08 §1.1). `pkill`'s matcher is not here: it is `pgrep`'s
//! ([`applet_pgrep::matcher`]), exactly as upstream shares one `process_matcher` module
//! between `pgrep`, `pkill` and `pidwait`. What this module holds is what upstream keeps in
//! `src/uu/pkill/src/pkill.rs`: the obsolete `-SIGNAL` scan and the shape of the sending
//! loop.

pub mod pkill;

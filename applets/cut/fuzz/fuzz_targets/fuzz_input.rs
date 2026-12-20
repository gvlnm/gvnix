#![no_main]
// G9: random stdin bytes against a fixed argument set.
//
// gvnix: the scaffold's version ran `cut` with no arguments, which is a usage error for
// every input, so the fuzzed bytes never reached a cutter. The mode, the delimiter and
// the rest of the flags are chosen from the first byte instead; the remaining bytes are
// stdin. The argument sets are the ones the spec card puts in scope (§2).
use libfuzzer_sys::fuzz_target;

const SETS: &[&[&str]] = &[
    &["-b1"],
    &["-c1-3"],
    &["-b", "2-,1,4-6"],
    &["-f1"],
    &["-f", "1,3", "-d", ","],
    &["-f", "-2", "-s"],
    &["-f", "2-", "--complement"],
    &["-z", "-f1,2"],
    &["-f1", "--output-delimiter=:"],
    &["-b1", "--output-delimiter=::"],
    &["-f1", "-d", "\n"],
    &["-f2", "-d", ""],
    &["-c", "1-", "-z", "-s", "--complement"],
];

fuzz_target!(|data: &[u8]| {
    let (set, stdin) = match data.split_first() {
        Some((b, rest)) => ((*b as usize) % SETS.len(), rest),
        None => (0, data),
    };
    let _ = gvnix_applet_api::testing::run::<applet_cut::Cut>(SETS[set], stdin);
});

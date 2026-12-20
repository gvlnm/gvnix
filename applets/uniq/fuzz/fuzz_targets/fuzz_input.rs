#![no_main]
// G9: random stdin bytes against a fixed argument set.
//
// gvnix: the scaffold's version ran `uniq` with no arguments, which is the one path every
// input already gets in the text suite; the interesting ones are the comparison options
// and the record separator. The flag set is chosen from the first byte, the rest of the
// bytes are stdin. Every set is one the spec card puts in scope (§2); the combinations
// are the ones the review says it fuzzes (`-f`/`-s`/`-w`/`-i`/`-z` together, over inputs
// whose last line has no terminator and whose lines cross the 128 KiB chunk boundary —
// the bytes libFuzzer generates do both without either being written out).
use libfuzzer_sys::fuzz_target;

const SETS: &[&[&str]] = &[
    &[],
    &["-c"],
    &["-d"],
    &["-D"],
    &["-u"],
    &["-i"],
    &["-z"],
    &["-z", "-c"],
    &["-f1"],
    &["-s2"],
    &["-w3"],
    &["-f1", "-s1"],
    &["-f1", "-w2", "-i"],
    &["-f1", "-s1", "-w2", "-i", "-z"],
    &["--all-repeated=prepend"],
    &["--all-repeated=separate"],
    &["--group"],
    &["--group=both"],
    &["--group=append", "-z"],
    &["-c", "-f1", "-z"],
    &["-u", "-d"],
    &["-D", "--all-repeated=separate"],
];

fuzz_target!(|data: &[u8]| {
    let (set, stdin) = match data.split_first() {
        Some((b, rest)) => ((*b as usize) % SETS.len(), rest),
        None => (0, data),
    };
    let _ = gvnix_applet_api::testing::run::<applet_uniq::Uniq>(SETS[set], stdin);
});

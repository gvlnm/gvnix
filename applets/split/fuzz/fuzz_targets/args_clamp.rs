//! G9's argument rewriting: the target (`fuzz_args.rs`) mutates a NUL-separated argument
//! vector freely, and this is the one thing about it that is not mutation — where the chunk
//! count is, and how large it may be.
//!
//! A chunk count is a number of files. `-n 76666668` on an empty input asks for 76 666 668
//! of them, and the applet creates them all — like the reference, which has no bound and
//! widens the suffix as it goes (`set_suffix_length`, `split.c:164-217`). That is seconds
//! of `open`/`close` (measured: 202 030 empty files inside libFuzzer's 5 s timeout at a
//! quarter of a million), and libFuzzer's timeout is a hang detector — a quarter of a
//! million empty files is not a hang. So a run of more than [`DIGITS_MAX`] digits in the
//! value of `-n`/`--number` is shortened here. That bounds the harness, not the applet:
//! every other argument reaches the applet unchanged, malformed and astronomical numbers
//! included, and the huge-count parses are pinned by the `args` unit tests and the
//! `-a 66542562175252` goldens.
//!
//! The count does not sit only in the argument after `-n`. glibc reads a cluster of short
//! options letter by letter and lets an option take the rest of its argument
//! (`src/args.rs:575-621`), and a long option may be abbreviated to any unambiguous prefix
//! of its name (`src/args.rs:511`), so the same number arrives as `-n 40`, `-n40`, `-un 40`,
//! `-un40`, `--number 40`, `--number=40`, `--numb 40`, … — while `-bn40` is `-b` with the
//! value `n40`, which is not a chunk count at all. The walk below replays those two rules,
//! plus which option takes a value at all, so that the answer is exact in both directions:
//! every count is shortened, and nothing else is rewritten. It follows the *shape* of the
//! option loop, not its value errors: after a value the reference rejects (`-b x -n 9e9`) the
//! run is over anyway, and a count that never reaches the applet needs no bound.
//!
//! Tested in `../../tests/fuzz_clamp.rs` — a test target of the applet crate, because
//! `applets/*/fuzz` is not part of the workspace and so nothing here would be compiled by a
//! gate otherwise. Run alone: `cargo test -p applet-split --test fuzz_clamp`.

/// Longer than this, a run of digits in a chunk count is shortened (see the header).
const DIGITS_MAX: usize = 4;

/// Shortens each run of digits to this many, leaving the shape of the value
/// (`l/12345`, `r/12/99999`) intact.
pub fn clamp_digits(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    let mut run = 0usize;
    for c in v.chars() {
        if c.is_ascii_digit() {
            if run < DIGITS_MAX {
                out.push(c);
            }
            run += 1;
        } else {
            run = 0;
            out.push(c);
        }
    }
    out
}

/// What one argument does in getopt's loop, and where a chunk count sits if it is in one.
enum Step {
    /// Not an option: an operand, or `-` for the stage input. glibc permutes operands to
    /// the end (`src/args.rs:570`), so the option loop goes on after them.
    Operand,
    /// An option, with no value to read: the loop goes on.
    Option,
    /// The value of this option is attached to it and is not a chunk count, or it is a
    /// chunk count at this byte index of the same argument (`-n40`, `--number=40`).
    CountHere(usize),
    /// This option takes a value and it is the next argument: not a chunk count.
    ValueNext,
    /// …or it is, and it is the next argument (`-n 40`, `-un 40`, `--number 40`).
    CountNext,
    /// The option loop does not get past this argument: `--`, an option that is not in
    /// GNU's table or is ambiguous, a value attached to an option that takes none, or
    /// `--help`/`--version`. Nothing after it creates a file.
    End,
}

/// What one letter of a cluster of short options does. GNU's optstring is
/// `"0123456789C:a:b:del:n:t:ux"` (`split.c:1370`, quoted at `src/args.rs:13`).
enum Short {
    /// `n`: the option whose value is the chunk count bounded here.
    Count,
    /// `b`, `l`, `C`, `a`, `t`: an option with a value. What follows one is that value and
    /// not another option, so the `n` inside it is not `-n` (`-bn40` is `-b` with `n40`).
    Other,
    /// `d`, `e`, `u`, `x` and the obsolete digit options `0`…`9`: no value, and the cluster
    /// goes on (`-2n40` is the obsolete `-2`, then `-n 40`).
    None,
    /// Not in the optstring: the applet answers `invalid option` and the run ends.
    Stop,
}

fn short(c: char) -> Short {
    match c {
        'n' => Short::Count,
        'b' | 'l' | 'C' | 'a' | 't' => Short::Other,
        'd' | 'e' | 'u' | 'x' | '0'..='9' => Short::None,
        _ => Short::Stop,
    }
}

/// Whether a long option takes a value, and `Ends` for the two that end the run.
#[derive(Clone, Copy)]
enum Arg {
    None,
    /// Attached only: `--numeric-suffixes 5` leaves `5` an operand (`args.rs:559-564`).
    Optional,
    Required,
    /// `--help`/`--version`: glibc prints from inside the loop and exits.
    Ends,
}

/// GNU's `long_options`, in its order (`src/args.rs:9-11`, which is `split.c:141-155`). Of
/// these only `--number` counts chunks. It and `--numeric-suffixes` are the two names that
/// begin with `n`, which is why `--n`, `--nu` and `--num` are ambiguous and `--numb` is
/// not; no name here is a prefix of another, so a prefix match against this list is what
/// `getopt_long` does.
const LONG: &[(&str, Arg)] = &[
    ("bytes", Arg::Required),
    ("lines", Arg::Required),
    ("line-bytes", Arg::Required),
    ("number", Arg::Required),
    ("elide-empty-files", Arg::None),
    ("unbuffered", Arg::None),
    ("suffix-length", Arg::Required),
    ("additional-suffix", Arg::Required),
    ("numeric-suffixes", Arg::Optional),
    ("hex-suffixes", Arg::Optional),
    ("filter", Arg::Required),
    ("verbose", Arg::None),
    ("separator", Arg::Required),
    ("help", Arg::Ends),
    ("version", Arg::Ends),
];

/// The option an abbreviation names: `None` for one that is unrecognized or ambiguous, both
/// of which end the run.
fn lookup_long(name: &str) -> Option<(&'static str, Arg)> {
    let mut found: Option<(&str, Arg)> = None;
    for (n, a) in LONG {
        if n.starts_with(name) {
            if found.is_some() {
                return None;
            }
            found = Some((n, *a));
        }
    }
    found
}

/// What this argument does to the option loop.
fn step(a: &str) -> Step {
    if a == "--" {
        // glibc's end of options (`src/args.rs:506`): everything after it is an operand.
        return Step::End;
    }
    if let Some(rest) = a.strip_prefix("--") {
        // a long option: its name ends at the first `=`, and an attached value begins
        // after it.
        let (name, at) = match rest.find('=') {
            Some(p) => (&rest[..p], Some(p + 1)),
            None => (rest, None),
        };
        let Some((full, kind)) = lookup_long(name) else {
            return Step::End;
        };
        let count = full == "number";
        return match (kind, at) {
            // `--verbose=5`, `--help=x`: glibc refuses an argument it did not ask for
            (Arg::None | Arg::Ends, Some(_)) => Step::End,
            (Arg::Ends, None) => Step::End,
            // `--verbose`, and `--numeric-suffixes 5`, whose value can only be attached and
            // is a suffix start, never a count
            (Arg::None | Arg::Optional, None) | (Arg::Optional, Some(_)) => Step::Option,
            (Arg::Required, Some(p)) if count => Step::CountHere(p),
            (Arg::Required, Some(_)) => Step::Option,
            (Arg::Required, None) if count => Step::CountNext,
            (Arg::Required, None) => Step::ValueNext,
        };
    }
    if !a.starts_with('-') || a == "-" {
        return Step::Operand;
    }
    // a cluster of short options, read letter by letter as getopt reads it
    for (i, c) in a.char_indices().skip(1) {
        match short(c) {
            Short::Count => {
                return if i + 1 < a.len() {
                    Step::CountHere(i + 1)
                } else {
                    Step::CountNext
                };
            }
            Short::Other => {
                return if i + 1 < a.len() {
                    Step::Option
                } else {
                    Step::ValueNext
                };
            }
            Short::Stop => return Step::End,
            Short::None => {}
        }
    }
    Step::Option
}

/// The arguments of a fuzz run: every chunk count shortened, nothing else touched.
pub fn clamp_args(args: &[&str]) -> Vec<String> {
    let mut out: Vec<String> = args.iter().map(|a| (*a).to_string()).collect();
    let mut i = 0;
    while i < out.len() {
        match step(&out[i]) {
            Step::Operand | Step::Option => i += 1,
            // the value of another option, or one already inside this argument
            Step::ValueNext => i += 2,
            Step::CountHere(at) => {
                let arg = std::mem::take(&mut out[i]);
                let (head, value) = arg.split_at(at);
                out[i] = format!("{head}{}", clamp_digits(value));
                i += 1;
            }
            Step::CountNext => {
                if i + 1 < out.len() {
                    out[i + 1] = clamp_digits(&out[i + 1]);
                }
                i += 2;
            }
            Step::End => break,
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn want(args: &[&str], expect: &[&str]) {
        let want: Vec<String> = expect.iter().map(|s| s.to_string()).collect();
        assert_eq!(clamp_args(args), want, "arguments {args:?}");
    }

    /// Every spelling getopt accepts for `-n`/`--number` has its count shortened, including
    /// the one the 2026-11-27 CI finding came in as: `- -un 08000004413917707971 964…`,
    /// where `u` is a flag and the number is a whole argument of its own.
    #[test]
    fn the_chunk_count_is_shortened_in_every_spelling() {
        want(&["-n", "08000004413917707971"], &["-n", "0800"]);
        want(&["-n76666668"], &["-n7666"]);
        want(&["-un", "76666668"], &["-un", "7666"]);
        want(&["-un76666668"], &["-un7666"]);
        want(&["-u", "-n76666668"], &["-u", "-n7666"]);
        want(&["-en", "900000000002682512826"], &["-en", "9000"]);
        want(&["-en900000000002682512826"], &["-en9000"]);
        // the obsolete digit options take no value, so an `n` after one is still `-n`
        want(&["-2n76666668"], &["-2n7666"]);
        want(&["-2n", "76666668"], &["-2n", "7666"]);
        want(&["-xn76666668"], &["-xn7666"]);
        want(&["--number", "76666668"], &["--number", "7666"]);
        want(&["--number=76666668"], &["--number=7666"]);
        want(&["--numbe", "76666668"], &["--numbe", "7666"]);
        want(&["--numb", "76666668"], &["--numb", "7666"]);
        want(&["--numb=76666668"], &["--numb=7666"]);
        // an operand does not stop getopt from reading the option after it
        want(&["-", "-n", "76666668"], &["-", "-n", "7666"]);
        // the value keeps its shape: `l/K/N` and `r/K/N` stay the forms they were
        want(&["-nl/12/999999999"], &["-nl/12/9999"]);
        want(&["-nr/2/76666668"], &["-nr/2/7666"]);
        want(&["--number=r/2/76666668"], &["--number=r/2/7666"]);
        // an option that takes a value ends its cluster, and the count after it is read
        want(
            &["-b", "76666668", "-n", "98765432"],
            &["-b", "76666668", "-n", "9876"],
        );
        want(
            &["--lines", "76666668", "--numb", "98765432"],
            &["--lines", "76666668", "--numb", "9876"],
        );
        want(
            &["--suffix-length=76666668", "-n", "98765432"],
            &["--suffix-length=76666668", "-n", "9876"],
        );
        want(
            &["--verbose", "-n", "98765432"],
            &["--verbose", "-n", "9876"],
        );
    }

    /// Nothing that is not a chunk count is rewritten.
    #[test]
    fn nothing_else_is_reached() {
        // `--n`, `--nu` and `--num` are ambiguous with `--numeric-suffixes`: not a count,
        // and the run ends there
        want(&["--n", "76666668"], &["--n", "76666668"]);
        want(&["--nu", "76666668"], &["--nu", "76666668"]);
        want(&["--num", "76666668"], &["--num", "76666668"]);
        want(
            &["--numeric-suffixes=76666668"],
            &["--numeric-suffixes=76666668"],
        );
        want(
            &["--numeric-suffixes=76666668", "-n", "98765432"],
            &["--numeric-suffixes=76666668", "-n", "9876"],
        );
        // an optional argument is attached only, so what follows is an operand
        want(
            &["--numeric-suffixes", "76666668"],
            &["--numeric-suffixes", "76666668"],
        );
        // a byte count, a suffix length, a separator: values of their own, and a `b`, `l`,
        // `C`, `a` or `t` earlier in a cluster swallows the rest of it — there is no `-n`
        // in `-bn40`
        want(&["-a", "66542562175252"], &["-a", "66542562175252"]);
        want(&["-bn76666668"], &["-bn76666668"]);
        want(&["-l2n76666668"], &["-l2n76666668"]);
        want(&["-Cn76666668"], &["-Cn76666668"]);
        want(&["-tn76666668"], &["-tn76666668"]);
        // `-b` takes the argument that only looks like `-n`, and what follows is an operand
        want(&["-b", "-n", "76666668"], &["-b", "-n", "76666668"]);
        // an unknown short or long option ends the run before any file is created
        want(&["-qn", "76666668"], &["-qn", "76666668"]);
        want(&["--nope", "-n", "76666668"], &["--nope", "-n", "76666668"]);
        // a value attached to an option that takes none, and `--help`: the loop is over
        want(
            &["--verbose=5", "-n", "76666668"],
            &["--verbose=5", "-n", "76666668"],
        );
        want(&["--help", "-n", "76666668"], &["--help", "-n", "76666668"]);
        // after `--` every argument is an operand
        want(&["--", "-n", "76666668"], &["--", "-n", "76666668"]);
        // an operand's digits name a file, never a count
        want(&["x76666668"], &["x76666668"]);
        want(&["-"], &["-"]);
        // `-n` with no argument after it: the applet's own error, and nothing to shorten
        want(&["-n"], &["-n"]);
    }

    /// A shortened value is still a value of the same shape.
    #[test]
    fn a_digit_run_keeps_its_shape() {
        assert_eq!(clamp_digits("76666668"), "7666");
        assert_eq!(clamp_digits("08000004413917707971"), "0800");
        assert_eq!(clamp_digits("l/12/999999999"), "l/12/9999");
        assert_eq!(clamp_digits("r/2/76666668"), "r/2/7666");
        assert_eq!(clamp_digits("1234"), "1234");
        assert_eq!(clamp_digits("12345"), "1234");
        assert_eq!(clamp_digits("9999x99999"), "9999x9999");
        assert_eq!(clamp_digits(""), "");
        assert_eq!(clamp_digits("x/y"), "x/y");
    }
}

//! In-process runs of sed over a fixed tree (G3). Every expectation below was produced by
//! GNU sed 4.9 in the reference container for the same arguments, input and files
//! (generated from GNU sed 4.9; the usage-error cases carry its complete text, home-page footer included, as gvnix now prints it).

use applet_sed::Sed;
use gvnix_applet_api::testing::run_env;
use std::path::PathBuf;

struct Case {
    args: &'static [&'static str],
    stdin: &'static [u8],
    stdout: &'static [u8],
    stderr: &'static [u8],
    code: u8,
    /// The contents of `o2` afterwards (`W o2`).
    o2: Option<&'static [u8]>,
}

const CASES: &[Case] = &[
    Case { args: &["p", "in"], stdin: b"", stdout: b"hello world\nhello world\nfoo bar\nfoo bar\nbaz\nbaz\nabc abc abc\nabc abc abc\n\n\nlast line\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "p", "in"], stdin: b"", stdout: b"hello world\nfoo bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/o/0/", "in"], stdin: b"", stdout: b"hell0 world\nf0o bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/o/0/g", "in"], stdin: b"", stdout: b"hell0 w0rld\nf00 bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/o/0/2", "in"], stdin: b"", stdout: b"hello w0rld\nfo0 bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/o/0/2g", "in"], stdin: b"", stdout: b"hello w0rld\nfo0 bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/abc/p", "in"], stdin: b"", stdout: b"abc abc abc\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["2,4d", "num"], stdin: b"", stdout: b"1\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["0~2d", "num"], stdin: b"", stdout: b"1\n3\n5\n7\n9\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["1~3p", "num"], stdin: b"", stdout: b"1\n1\n2\n3\n4\n4\n5\n6\n7\n7\n8\n9\n10\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "$p", "num"], stdin: b"", stdout: b"10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["1!G;h;$!d", "num"], stdin: b"", stdout: b"10\n9\n8\n7\n6\n5\n4\n3\n2\n1\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &[":a;N;$!ba;s/\\n/,/g", "num"], stdin: b"", stdout: b"1,2,3,4,5,6,7,8,9,10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &[":a;s/a/b/;ta", "in"], stdin: b"", stdout: b"hello world\nfoo bbr\nbbz\nbbc bbc bbc\n\nlbst line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-e", "s/abc/X/", "-e", "t", "-e", "s/$/ (none)/", "in"], stdin: b"", stdout: b"hello world (none)\nfoo bar (none)\nbaz (none)\nX abc abc\n (none)\nlast line (none)\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["y/abc/xyz/", "in"], stdin: b"", stdout: b"hello world\nfoo yxr\nyxz\nxyz xyz xyz\n\nlxst line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["2a\\appended", "num"], stdin: b"", stdout: b"1\n2\nappended\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["2i\\inserted", "num"], stdin: b"", stdout: b"1\ninserted\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["2c\\changed", "num"], stdin: b"", stdout: b"1\nchanged\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["2,4c\\changed", "num"], stdin: b"", stdout: b"1\nchanged\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["1a foo", "num"], stdin: b"", stdout: b"1\nfoo\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["5q", "num"], stdin: b"", stdout: b"1\n2\n3\n4\n5\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["5Q", "num"], stdin: b"", stdout: b"1\n2\n3\n4\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["q5", "num"], stdin: b"", stdout: b"1\n", stderr: b"", code: 5, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "l", "ctl"], stdin: b"", stdout: b"tab\\there\\001ctl\\\\back$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["l 5", "ctl"], stdin: b"", stdout: b"tab\\\n\\the\\\nre\\\n\\001\\\nctl\\\n\\\\ba\\\nck$\ntab\there\x01ctl\\back\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-l", "3", "-n", "l", "in"], stdin: b"", stdout: b"he\\\nll\\\no \\\nwo\\\nrl\\\nd$\nfo\\\no \\\nba\\\nr$\nba\\\nz$\nab\\\nc \\\nab\\\nc \\\nab\\\nc$\n$\nla\\\nst\\\n l\\\nin\\\ne$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "s/(o)(.)/\\2\\1/g", "in"], stdin: b"", stdout: b"hell owrold\nfoo bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/\\(o\\)\\(.\\)/\\2\\1/g", "in"], stdin: b"", stdout: b"hell owrold\nfoo bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/o*/X/g", "in"], stdin: b"", stdout: b"XhXeXlXlX XwXrXlXdX\nXfX XbXaXrX\nXbXaXzX\nXaXbXcX XaXbXcX XaXbXcX\nX\nXlXaXsXtX XlXiXnXeX\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/x*/-/g", "in"], stdin: b"", stdout: b"-h-e-l-l-o- -w-o-r-l-d-\n-f-o-o- -b-a-r-\n-b-a-z-\n-a-b-c- -a-b-c- -a-b-c-\n-\n-l-a-s-t- -l-i-n-e-\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/world/\\U&/", "in"], stdin: b"", stdout: b"hello WORLD\nfoo bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/\\(\\w\\+\\) \\(\\w\\+\\)/\\u\\2 \\l\\1/", "in"], stdin: b"", stdout: b"World hello\nBar foo\nbaz\nAbc abc abc\n\nLine last\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["=", "in"], stdin: b"", stdout: b"1\nhello world\n2\nfoo bar\n3\nbaz\n4\nabc abc abc\n5\n\n6\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-s", "-n", "$p", "f1", "f2"], stdin: b"", stdout: b"b\nd", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "$p", "f1", "f2"], stdin: b"", stdout: b"d", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["p", "f2"], stdin: b"", stdout: b"c\nc\nd\nd", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["F", "f1"], stdin: b"", stdout: b"f1\na\nf1\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/foo/,/abc/p", "in"], stdin: b"", stdout: b"foo bar\nbaz\nabc abc abc\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "0,/l/p", "in"], stdin: b"", stdout: b"hello world\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "3,+2p", "num"], stdin: b"", stdout: b"3\n4\n5\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "3,~4p", "num"], stdin: b"", stdout: b"3\n4\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "5,2p", "num"], stdin: b"", stdout: b"5\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/foo/{p;p}", "in"], stdin: b"", stdout: b"foo bar\nfoo bar\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["n;d", "num"], stdin: b"", stdout: b"1\n3\n5\n7\n9\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$!N;s/\\n/-/", "num"], stdin: b"", stdout: b"1-2\n3-4\n5-6\n7-8\n9-10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;P;D", "num"], stdin: b"", stdout: b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N", "num"], stdin: b"", stdout: b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["G", "f1"], stdin: b"", stdout: b"a\n\nb\n\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["H;$!d;x", "f1"], stdin: b"", stdout: b"\na\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["x", "f1"], stdin: b"", stdout: b"\na\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["z;s/^$/empty/", "f1"], stdin: b"", stdout: b"empty\nempty\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-z", "s/\\n/,/g", "num"], stdin: b"", stdout: b"1,2,3,4,5,6,7,8,9,10,", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/a/w /dev/stdout", "in"], stdin: b"", stdout: b"foo bar\nbaz\nabc abc abc\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["r extra", "f1"], stdin: b"", stdout: b"a\nx\nb\nx\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["R extra", "num"], stdin: b"", stdout: b"1\nx\n2\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/\\n/", "f1"], stdin: b"", stdout: b"\n\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "s/a|ab/X/", "in"], stdin: b"", stdout: b"hello world\nfoo bXr\nbXz\nXc abc abc\n\nlXst line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "s/(a|ab)(c|bcd)?/[\\1][\\2]/", "in"], stdin: b"", stdout: b"hello world\nfoo b[a][]r\nb[a][]z\n[ab][c] abc abc\n\nl[a][]st line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/A/x/I", "f1"], stdin: b"", stdout: b"x\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$a end", "nonl"], stdin: b"", stdout: b"one\ntwo\nthree\nend\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$i before", "nonl"], stdin: b"", stdout: b"one\ntwo\nbefore\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$r extra", "nonl"], stdin: b"", stdout: b"one\ntwo\nthree\nx\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$=", "nonl"], stdin: b"", stdout: b"one\ntwo\n3\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "$l", "nonl"], stdin: b"", stdout: b"three$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["p", "nonl", "f1"], stdin: b"", stdout: b"one\none\ntwo\ntwo\nthree\nthree\na\na\nb\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-s", "$!d", "nonl", "f1"], stdin: b"", stdout: b"three\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;N;D", "nonl"], stdin: b"", stdout: b"two\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$q", "nonl"], stdin: b"", stdout: b"one\ntwo\nthree\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["0,/o/s//0/", "nonl"], stdin: b"", stdout: b"0ne\ntwo\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;s/^b/X/M", "f1"], stdin: b"", stdout: b"a\nX\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;s/a$/X/M", "f1"], stdin: b"", stdout: b"X\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/./X/g", "u8"], stdin: b"", stdout: b"XXXX\nXXXXX\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["y/é/e/", "u8"], stdin: b"", stdout: b"cafe\n\xc3\x89cole\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "l", "u8"], stdin: b"", stdout: b"caf\\303\\251$\n\\303\\211cole$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "l", "bad"], stdin: b"", stdout: b"a\\377b$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/b/\\d065\\o102\\x43\\cA/", "f1"], stdin: b"", stdout: b"a\nABC\x01\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/[/]/x/", "f1"], stdin: b"", stdout: b"a\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$!N; /^\\(.*\\)\\n.*$/!P; D", "num"], stdin: b"", stdout: b"10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["1h;1!H;$!d;x;s/\\n/ /g", "num"], stdin: b"", stdout: b"1 2 3 4 5 6 7 8 9 10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/l*/X/2", "in"], stdin: b"", stdout: b"hXello world\nfXoo bar\nbXaz\naXbc abc abc\n\nlaXst line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/^/>/g", "in"], stdin: b"", stdout: b">hello world\n>foo bar\n>baz\n>abc abc abc\n>\n>last line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/A/;T;s/$/!/", "f1"], stdin: b"", stdout: b"A!\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/A/;tx;s/$/?/;:x", "f1"], stdin: b"", stdout: b"A\nb?\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "2,8!{p;=}", "num"], stdin: b"", stdout: b"1\n1\n9\n9\n10\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["3~0p", "num"], stdin: b"", stdout: b"1\n2\n3\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "3,6{ 1,4p }", "num"], stdin: b"", stdout: b"3\n4\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "-e", "5,8b inside", "-e", "1,5{", "-e", "s/^/^/p", "-e", ":inside", "-e", "s/$/$/p", "-e", "}", "num"], stdin: b"", stdout: b"^1\n^1$\n^2\n^2$\n^3\n^3$\n^4\n^4$\n5$\n6$\n7$\n8$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-s", "n;s/^/X/", "f1", "f2"], stdin: b"", stdout: b"a\nXb\nc\nXd", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "-s", "N;s/\\n/+/;p", "num", "f1"], stdin: b"", stdout: b"1+2\n3+4\n5+6\n7+8\n9+10\na+b\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "p;q"], stdin: b"a", stdout: b"a\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["0r extra", "f1"], stdin: b"", stdout: b"x\na\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["W o2", "nonl"], stdin: b"", stdout: b"one\ntwo\nthree", stderr: b"", code: 0, o2: Some(b"one\ntwo\nthree") },
    Case { args: &[], stdin: b"", stdout: b"", stderr: b"Usage: sed [OPTION]... {script-only-if-no-other-script} [input-file]...\n\n  -n, --quiet, --silent\n                 suppress automatic printing of pattern space\n      --debug\n                 annotate program execution\n  -e script, --expression=script\n                 add the script to the commands to be executed\n  -f script-file, --file=script-file\n                 add the contents of script-file to the commands to be executed\n  --follow-symlinks\n                 follow symlinks when processing in place\n  -i[SUFFIX], --in-place[=SUFFIX]\n                 edit files in place (makes backup if SUFFIX supplied)\n  -l N, --line-length=N\n                 specify the desired line-wrap length for the `l' command\n  --posix\n                 disable all GNU extensions.\n  -E, -r, --regexp-extended\n                 use extended regular expressions in the script\n                 (for portability use POSIX -E).\n  -s, --separate\n                 consider files as separate rather than as a single,\n                 continuous long stream.\n      --sandbox\n                 operate in sandbox mode (disable e/r/w commands).\n  -u, --unbuffered\n                 load minimal amounts of data from the input files and flush\n                 the output buffers more often\n  -z, --null-data\n                 separate lines by NUL characters\n      --help     display this help and exit\n      --version  output version information and exit\n\nIf no -e, --expression, -f, or --file option is given, then the first\nnon-option argument is taken as the sed script to interpret.  All\nremaining arguments are names of input files; if no input files are\nspecified, then the standard input is read.\n\nGNU sed home page: <https://www.gnu.org/software/sed/>.\nGeneral help using GNU software: <https://www.gnu.org/gethelp/>.\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 3: unterminated `s' command\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["-e", "p", "-e", "{"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #2, char 0: unmatched `{'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["k"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 1: unknown command: `k'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["b x"], stdin: b"a\n", stdout: b"", stderr: b"sed: can't find label for jump to `x'\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["s//x/"], stdin: b"a\n", stdout: b"", stderr: b"sed: -e expression #1, char 0: no previous regular expression\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["p", "nope", "f1"], stdin: b"", stdout: b"a\na\nb\nb\n", stderr: b"sed: can't read nope: No such file or directory\n", code: 2, o2: Some(b"a\nb\n") },
    Case { args: &["-f", "nope"], stdin: b"a\n", stdout: b"", stderr: b"sed: couldn't open file nope: No such file or directory\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "z"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 1: unknown command: `z'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "3~2p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: unknown command: `~'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["v4.10"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 5: expected newer version of sed\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["v4.9"], stdin: b"x\n", stdout: b"x\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "/l{-2,4}/p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 9: Invalid content of \\{\\}\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["/l\\{1,2}/p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 9: Unmatched \\{\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--bogus"], stdin: b"", stdout: b"", stderr: b"sed: unrecognized option '--bogus'\nUsage: sed [OPTION]... {script-only-if-no-other-script} [input-file]...\n\n  -n, --quiet, --silent\n                 suppress automatic printing of pattern space\n      --debug\n                 annotate program execution\n  -e script, --expression=script\n                 add the script to the commands to be executed\n  -f script-file, --file=script-file\n                 add the contents of script-file to the commands to be executed\n  --follow-symlinks\n                 follow symlinks when processing in place\n  -i[SUFFIX], --in-place[=SUFFIX]\n                 edit files in place (makes backup if SUFFIX supplied)\n  -l N, --line-length=N\n                 specify the desired line-wrap length for the `l' command\n  --posix\n                 disable all GNU extensions.\n  -E, -r, --regexp-extended\n                 use extended regular expressions in the script\n                 (for portability use POSIX -E).\n  -s, --separate\n                 consider files as separate rather than as a single,\n                 continuous long stream.\n      --sandbox\n                 operate in sandbox mode (disable e/r/w commands).\n  -u, --unbuffered\n                 load minimal amounts of data from the input files and flush\n                 the output buffers more often\n  -z, --null-data\n                 separate lines by NUL characters\n      --help     display this help and exit\n      --version  output version information and exit\n\nIf no -e, --expression, -f, or --file option is given, then the first\nnon-option argument is taken as the sed script to interpret.  All\nremaining arguments are names of input files; if no input files are\nspecified, then the standard input is read.\n\nGNU sed home page: <https://www.gnu.org/software/sed/>.\nGeneral help using GNU software: <https://www.gnu.org/gethelp/>.\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["w nodir/x"], stdin: b"a\n", stdout: b"", stderr: b"sed: couldn't open file nodir/x: No such file or directory\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["-i", "p"], stdin: b"", stdout: b"", stderr: b"sed: no input files\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["p", "sub"], stdin: b"", stdout: b"", stderr: b"sed: read error on sub: Is a directory\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["--expression=p", "--quiet", "f1"], stdin: b"", stdout: b"a\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-u", "-e", "p", "f1"], stdin: b"", stdout: b"a\na\nb\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-f", "s.sed", "f1"], stdin: b"", stdout: b"A\nb\nend\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "#n", "f1"], stdin: b"", stdout: b"", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-i", "s/a/A/", "o2"], stdin: b"", stdout: b"", stderr: b"", code: 0, o2: Some(b"A\nb\n") },
    Case { args: &["-i.bak", "s/a/A/", "o2"], stdin: b"", stdout: b"", stderr: b"", code: 0, o2: Some(b"A\nb\n") },
    Case { args: &["-i", "s/a/A/", "nope", "o2"], stdin: b"", stdout: b"", stderr: b"sed: can't read nope: No such file or directory\n", code: 2, o2: Some(b"A\nb\n") },
    Case { args: &["-i", "s/a/A/", "sub"], stdin: b"", stdout: b"", stderr: b"sed: couldn't edit sub: not a regular file\n", code: 4, o2: Some(b"a\nb\n") },
    Case { args: &["-i", "1d;$a end", "o2", "f1"], stdin: b"", stdout: b"", stderr: b"", code: 0, o2: Some(b"b\nend\n") },
    Case { args: &["-i", "q", "o2", "f1"], stdin: b"", stdout: b"", stderr: b"", code: 0, o2: Some(b"a\n") },
    Case { args: &["-f", "-", "f1"], stdin: b"p\n", stdout: b"a\na\nb\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-s", "F", "-", "f1"], stdin: b"x\n", stdout: b"-\nx\nf1\na\nf1\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "s/a/b/i"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 7: unknown option to `s'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "0,/a/p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 6: invalid usage of line address 0\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "1,~2p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 3: unexpected `,'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "a foo"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 3: expected \\ after `a', `c' or `i'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "i\\"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: incomplete command\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["--posix", "W x"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 1: unknown command: `W'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/w o2", "f1"], stdin: b"", stdout: b"b\nb\n", stderr: b"", code: 0, o2: Some(b"b\n") },
    Case { args: &["-n", "l 0", "in"], stdin: b"", stdout: b"hello world$\nfoo bar$\nbaz$\nabc abc abc$\n$\nlast line$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-l", "1", "-n", "l", "f1"], stdin: b"", stdout: b"\\\na$\n\\\nb$\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;y/\\nab/|AB/", "f1"], stdin: b"", stdout: b"A|B\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["a\\", "f1"], stdin: b"", stdout: b"a\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["a\\\n  kept\\\nsecond", "f1"], stdin: b"", stdout: b"a\n  kept\nsecond\nb\n  kept\nsecond\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["a foo\\nbar", "f1"], stdin: b"", stdout: b"a\nfoo\nbar\nb\nfoo\nbar\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["1~0p;3,~=", "num"], stdin: b"", stdout: b"1\n1\n2\n3\n3\n4\n5\n6\n7\n8\n9\n10\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "1,~/x/p", "num"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 4: unknown command: `/'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["v"], stdin: b"x\n", stdout: b"x\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["v4"], stdin: b"x\n", stdout: b"x\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["v4.a"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 4: expected newer version of sed\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["v999"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 4: expected newer version of sed\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "/l{,/p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 5: Unmatched \\{\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "/l{d,}/p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 7: Invalid content of \\{\\}\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/l\\{,\\}/p", "in"], stdin: b"", stdout: b"hello world\nfoo bar\nbaz\nabc abc abc\n\nlast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/\\(a/b/"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 8: Unmatched ( or \\(\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["y/ab/x/"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 7: strings for `y' command are different lengths\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/gg"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 8: multiple `g' options to `s' command\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/pp"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 8: multiple `p' options to `s' command\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/0"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 7: number option to `s' command may not be zero\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/x"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 7: unknown option to `s'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["s/a/b/2/3"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 8: unknown option to `s'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &[": "], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: \":\" lacks a label\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["}"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 1: unexpected `}'\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["1,2q"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 4: command only uses one address\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["0p"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: invalid usage of line address 0\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["=x"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: extra characters after command\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["/x"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 2: unterminated address regex\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["\\%x"], stdin: b"", stdout: b"", stderr: b"sed: -e expression #1, char 3: unterminated address regex\n", code: 1, o2: Some(b"a\nb\n") },
    Case { args: &["-z", "l;="], stdin: b"a\x00b\x00", stdout: b"a$\x001\x00a\x00b$\x002\x00b\x00", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-z", "i foo"], stdin: b"x\x00", stdout: b"foo\x00x\x00", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-z", "a foo"], stdin: b"x\x00", stdout: b"x\x00foo\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/.*/\\L&/;s/^./\\u&/", "in"], stdin: b"", stdout: b"Hello world\nFoo bar\nBaz\nAbc abc abc\n\nLast line\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-E", "s/(.)(.)/\\2\\1/g"], stdin: b"a\x00b\x00", stdout: b"\x00a\x00b", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["s/[\\n]/X/;N;s/[\\n]/Y/", "f1"], stdin: b"", stdout: b"aYb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;s/a.b/X/M", "f1"], stdin: b"", stdout: b"a\nb\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["N;s/a.b/X/", "f1"], stdin: b"", stdout: b"X\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$!d;x", "nonl"], stdin: b"", stdout: b"\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$!d;H;x", "nonl"], stdin: b"", stdout: b"\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["$!d;g", "nonl"], stdin: b"", stdout: b"\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["h;x", "nonl"], stdin: b"", stdout: b"one\ntwo\nthree", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-n", "/[<>;]/p"], stdin: b"a<b\nc\n", stdout: b"a<b\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["R nonl", "f1"], stdin: b"", stdout: b"a\none\nb\ntwo\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
    Case { args: &["-e", "R nonl", "-e", "r extra", "num"], stdin: b"", stdout: b"1\none\nx\n2\ntwo\nx\n3\nthreex\n4\nx\n5\nx\n6\nx\n7\nx\n8\nx\n9\nx\n10\nx\n", stderr: b"", code: 0, o2: Some(b"a\nb\n") },
];

fn fixture(d: &PathBuf) {
    use std::os::unix::fs::PermissionsExt;
    if d.exists() {
        let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o755));
        let _ = std::fs::remove_dir_all(d);
    }
    std::fs::create_dir_all(d.join("sub")).unwrap();
    let w = |n: &str, b: &[u8]| std::fs::write(d.join(n), b).unwrap();
    w(
        "in",
        b"hello world\nfoo bar\nbaz\nabc abc abc\n\nlast line\n",
    );
    w("num", b"1\n2\n3\n4\n5\n6\n7\n8\n9\n10\n");
    w("f1", b"a\nb\n");
    w("f2", b"c\nd");
    w("ctl", b"tab\there\x01ctl\\back\n");
    w("extra", b"x\n");
    w("u8", "caf\u{e9}\n\u{c9}cole\n".as_bytes());
    w("bad", b"a\xffb\n");
    w("nonl", b"one\ntwo\nthree");
    w("s.sed", b"s/a/A/\n$a\\\nend\n");
    w("o2", b"a\nb\n");
}

#[test]
fn every_case_as_gnu() {
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("sed-engine-{}", std::process::id()));
    // SAFETY: the only test of this binary; the in-process runs read their cwd from it.
    unsafe {
        std::env::set_var("GVNIX_TEST_CWD", &d);
    }
    let mut failed = Vec::new();
    for c in CASES {
        fixture(&d);
        let o = run_env::<Sed>(c.args, c.stdin, &[("LC_ALL", "C.UTF-8")]);
        let o2 = std::fs::read(d.join("o2")).ok();
        if o.stdout != c.stdout
            || o.stderr != c.stderr
            || o.code != c.code
            || (c.o2.is_some() && o2.as_deref() != c.o2)
        {
            failed.push(format!(
                "{:?}: stdout {:?} (want {:?}), stderr {:?} (want {:?}), code {} (want {})",
                c.args,
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(c.stdout),
                String::from_utf8_lossy(&o.stderr),
                String::from_utf8_lossy(c.stderr),
                o.code,
                c.code
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&d);
    assert!(
        failed.is_empty(),
        "{} cases differ:\n{}",
        failed.len(),
        failed.join("\n")
    );
}

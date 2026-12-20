// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

// upstream: vendor/uutils-coreutils/src/uu/du/src/du.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
// lines 65-81 (`mod options`), verbatim except `VERBOSE` (uutils has a `-v/--verbose` that
// GNU's `du` does not have: `du -v` is `invalid option -- 'v'`, so declaring it would be
// wrong) and with `HELP`/`VERSION` added as clap option ids (GNU's
// `GETOPT_HELP_OPTION_DECL`/`…_VERSION_…`, du.c:240-241). The record is in ../UPSTREAM.md.

pub const HELP: &str = "help";
pub const VERSION: &str = "version";
pub const NULL: &str = "0";
pub const ALL: &str = "all";
pub const APPARENT_SIZE: &str = "apparent-size";
pub const BLOCK_SIZE: &str = "block-size";
pub const BYTES: &str = "b";
pub const TOTAL: &str = "c";
pub const MAX_DEPTH: &str = "d";
pub const HUMAN_READABLE: &str = "h";
pub const BLOCK_SIZE_1K: &str = "k";
pub const COUNT_LINKS: &str = "count-links";
pub const BLOCK_SIZE_1M: &str = "m";
pub const SEPARATE_DIRS: &str = "separate-dirs";
pub const SUMMARIZE: &str = "summarize";
pub const THRESHOLD: &str = "threshold";
pub const SI: &str = "si";
pub const TIME: &str = "time";
pub const TIME_STYLE: &str = "time-style";
pub const ONE_FILE_SYSTEM: &str = "one-file-system";
pub const DEREFERENCE: &str = "dereference";
pub const DEREFERENCE_ARGS: &str = "dereference-args";
pub const NO_DEREFERENCE: &str = "no-dereference";
pub const INODES: &str = "inodes";
pub const EXCLUDE: &str = "exclude";
pub const EXCLUDE_FROM: &str = "exclude-from";
pub const FILES0_FROM: &str = "files0-from";
pub const OPERANDS: &str = "FILE";

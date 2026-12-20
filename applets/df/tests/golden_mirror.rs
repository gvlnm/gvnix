//! The golden suites, run in this process. Generated from
//! `tests/golden/{text,errors,edge}.yaml` by `tests/golden-mirror.py`; do not edit by
//! hand — change the yaml and re-run the generator. Same arguments, same mount-table and
//! statfs fixtures (by path instead of copied into a case directory), same expected bytes.
//!
//! Not mirrored: the `structured` suite (its cases use the core's reserved options, which
//! `gvnix_applet_api::testing` does not process), `describe:`/`actions:` cases, the pipeline
//! suite, and the cases whose files live in a case directory — all of those are checked by
//! `cargo xtask golden df`, and the actions and describe behaviour by the unit tests in
//! `src/actions.rs` and `src/plan.rs`.

use applet_df::Df;
use gvnix_applet_api::testing::{RunOutput, run_env};

fn check(id: &str, args: &[&str], env: &[(&str, &str)], out: &str, err: &str, code: u8) {
    let o: RunOutput = run_env::<Df>(args, &[], env);
    assert_eq!(
        o.code,
        code,
        "{id}: exit code, stderr {}",
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&o.stdout), out, "{id}: stdout");
    assert_eq!(String::from_utf8_lossy(&o.stderr), err, "{id}: stderr");
}

/// The text suite's `df-default`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_default() {
    check(
        "df-default",
        &[],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\ntmpfs              65536       0     65536   0% /dev\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nserver:/one         4000    2400      1200  67% /mnt/a\nserver:/two         4000    2400      1200  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-a`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_a() {
    check(
        "df-a",
        &["-a"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\n/dev/sda1        3600000 3599600       200 100% /home\ntmpfs              65536       0     65536   0% /dev\ndevpts                 0       0         0    - /dev/pts\nproc                   0       0         0    - /proc\nsysfs                  0       0         0    - /sys\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdb1              0       0         0    - /mnt/empty\n/dev/sdc1           8000    4000      3600  53% /opt\n/dev/sdc9           8000    4000      3600  53% /opt\nnone                2000    1000      1000  50% /mnt/bind\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/data\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nsysfs                  0       0         0    - /sys/masked\nserver:/one         4000    2400      1200  67% /mnt/a\nserver:/two         4000    2400      1200  67% /mnt/b\nudev               65536       0     65536   0% /run/udev\n/dev/loop77         8000    8000         0 100% /dev/shm\n",
        "",
        0,
    );
}

/// The text suite's `df-l`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_l() {
    check(
        "df-l",
        &["-l"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\ntmpfs              65536       0     65536   0% /dev\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\n",
        "",
        0,
    );
}

/// The text suite's `df-h`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_h() {
    check(
        "df-h",
        &["-h"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem      Size  Used Avail Use% Mounted on\n/dev/sda1       3.9G  2.7G  782M  78% /\ntmpfs            64M     0   64M   0% /dev\nserver:/export 1000M  750M  125M  86% /mnt/nfs\n/dev/sdc9       7.9M  4.0M  3.6M  53% /opt\n/dev/sde1       4.0M  2.0M  2.0M  50% /media/My Disk\n/dev/sdd1        16M   16M  400K  98% /mnt/srv\nserver:/one     4.0M  2.4M  1.2M  67% /mnt/a\nserver:/two     4.0M  2.4M  1.2M  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-H`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_H() {
    check(
        "df-H",
        &["-H"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem      Size  Used Avail Use% Mounted on\n/dev/sda1       4.1G  2.9G  820M  78% /\ntmpfs            68M     0   68M   0% /dev\nserver:/export  1.1G  787M  132M  86% /mnt/nfs\n/dev/sdc9       8.2M  4.1M  3.7M  53% /opt\n/dev/sde1       4.1M  2.0M  2.0M  50% /media/My Disk\n/dev/sdd1        17M   16M  410k  98% /mnt/srv\nserver:/one     4.1M  2.5M  1.3M  67% /mnt/a\nserver:/two     4.1M  2.5M  1.3M  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-i`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_i() {
    check(
        "df-i",
        &["-i"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Inodes IUsed IFree IUse% Mounted on\n/dev/sda1       65536  5536 60000    9% /\ntmpfs          100000     1 99999    1% /dev\nserver:/export    500   100   400   20% /mnt/nfs\n/dev/sdc9         100    50    50   50% /opt\n/dev/sde1          64    32    32   50% /media/My Disk\n/dev/sdd1          80    72     8   90% /mnt/srv\nserver:/one        20    10    10   50% /mnt/a\nserver:/two        20    10    10   50% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-T`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_T() {
    check(
        "df-T",
        &["-T"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type  1K-blocks    Used Available Use% Mounted on\n/dev/sda1      ext4    4000000 2800000    800000  78% /\ntmpfs          tmpfs     65536       0     65536   0% /dev\nserver:/export nfs4    1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9      ext4       8000    4000      3600  53% /opt\n/dev/sde1      ext4       4000    1952      1952  50% /media/My Disk\n/dev/sdd1      ext4      16000   15600       400  98% /mnt/srv\nserver:/one    nfs        4000    2400      1200  67% /mnt/a\nserver:/two    nfs        4000    2400      1200  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-P`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_P() {
    check(
        "df-P",
        &["-P"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1024-blocks    Used Available Capacity Mounted on\n/dev/sda1          4000000 2800000    800000      78% /\ntmpfs                65536       0     65536       0% /dev\nserver:/export     1024000  768000    128000      86% /mnt/nfs\n/dev/sdc9             8000    4000      3600      53% /opt\n/dev/sde1             4000    1952      1952      50% /media/My Disk\n/dev/sdd1            16000   15600       400      98% /mnt/srv\nserver:/one           4000    2400      1200      67% /mnt/a\nserver:/two           4000    2400      1200      67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-k`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_k() {
    check(
        "df-k",
        &["-k"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\ntmpfs              65536       0     65536   0% /dev\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nserver:/one         4000    2400      1200  67% /mnt/a\nserver:/two         4000    2400      1200  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-B`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_B() {
    check(
        "df-B",
        &["-B", "1536"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1.6kB-blocks    Used Available Use% Mounted on\n/dev/sda1           2666667 1866667    533334  78% /\ntmpfs                 43691       0     43691   0% /dev\nserver:/export       682667  512000     85334  86% /mnt/nfs\n/dev/sdc9              5334    2667      2400  53% /opt\n/dev/sde1              2667    1302      1302  50% /media/My Disk\n/dev/sdd1             10667   10400       267  98% /mnt/srv\nserver:/one            2667    1600       800  67% /mnt/a\nserver:/two            2667    1600       800  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-i-T`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_i_T() {
    check(
        "df-i-T",
        &["-i", "-T"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type  Inodes IUsed IFree IUse% Mounted on\n/dev/sda1      ext4   65536  5536 60000    9% /\ntmpfs          tmpfs 100000     1 99999    1% /dev\nserver:/export nfs4     500   100   400   20% /mnt/nfs\n/dev/sdc9      ext4     100    50    50   50% /opt\n/dev/sde1      ext4      64    32    32   50% /media/My Disk\n/dev/sdd1      ext4      80    72     8   90% /mnt/srv\nserver:/one    nfs       20    10    10   50% /mnt/a\nserver:/two    nfs       20    10    10   50% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-output`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_output() {
    check(
        "df-output",
        &["--output=source,pcent"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Use%\n/dev/sda1       78%\ntmpfs            0%\nserver:/export  86%\n/dev/sdc9       53%\n/dev/sde1       50%\n/dev/sdd1       98%\nserver:/one     67%\nserver:/two     67%\n",
        "",
        0,
    );
}

/// The text suite's `df-output-all`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_output_all() {
    check(
        "df-output-all",
        &["--output"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type  Inodes IUsed IFree IUse% 1K-blocks    Used  Avail Use% File Mounted on\n/dev/sda1      ext4   65536  5536 60000    9%   4000000 2800000 800000  78% -    /\ntmpfs          tmpfs 100000     1 99999    1%     65536       0  65536   0% -    /dev\nserver:/export nfs4     500   100   400   20%   1024000  768000 128000  86% -    /mnt/nfs\n/dev/sdc9      ext4     100    50    50   50%      8000    4000   3600  53% -    /opt\n/dev/sde1      ext4      64    32    32   50%      4000    1952   1952  50% -    /media/My Disk\n/dev/sdd1      ext4      80    72     8   90%     16000   15600    400  98% -    /mnt/srv\nserver:/one    nfs       20    10    10   50%      4000    2400   1200  67% -    /mnt/a\nserver:/two    nfs       20    10    10   50%      4000    2400   1200  67% -    /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-output-file`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_output_file() {
    check(
        "df-output-file",
        &["--output=source,target,file"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Mounted on     File\n/dev/sda1      /              -\ntmpfs          /dev           -\nserver:/export /mnt/nfs       -\n/dev/sdc9      /opt           -\n/dev/sde1      /media/My Disk -\n/dev/sdd1      /mnt/srv       -\nserver:/one    /mnt/a         -\nserver:/two    /mnt/b         -\n",
        "",
        0,
    );
}

/// The text suite's `df-t`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_t() {
    check(
        "df-t",
        &["-t", "ext4"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\n",
        "",
        0,
    );
}

/// The text suite's `df-x`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_x() {
    check(
        "df-x",
        &["-x", "tmpfs"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nserver:/one         4000    2400      1200  67% /mnt/a\nserver:/two         4000    2400      1200  67% /mnt/b\n",
        "",
        0,
    );
}

/// The text suite's `df-t-x`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_t_x() {
    check(
        "df-t-x",
        &["-t", "ext4", "-t", "nfs", "-x", "nfs"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "",
        "df: file system type ‘nfs’ both selected and excluded\n",
        1,
    );
}

/// The text suite's `df-t-none`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_t_none() {
    check(
        "df-t-none",
        &["-t", "nosuchtype"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "",
        "df: no file systems processed\n",
        1,
    );
}

/// The text suite's `df-total`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_total() {
    check(
        "df-total",
        &["--total"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\ntmpfs              65536       0     65536   0% /dev\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nserver:/one         4000    2400      1200  67% /mnt/a\ntotal            5121536 3591952   1000688  79% -\n",
        "",
        0,
    );
}

/// The text suite's `df-total-h`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_total_h() {
    check(
        "df-total-h",
        &["--total", "-h"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem      Size  Used Avail Use% Mounted on\n/dev/sda1       3.9G  2.7G  782M  78% /\ntmpfs            64M     0   64M   0% /dev\nserver:/export 1000M  750M  125M  86% /mnt/nfs\n/dev/sdc9       7.9M  4.0M  3.6M  53% /opt\n/dev/sde1       4.0M  2.0M  2.0M  50% /media/My Disk\n/dev/sdd1        16M   16M  400K  98% /mnt/srv\nserver:/one     4.0M  2.4M  1.2M  67% /mnt/a\ntotal           4.9G  3.5G  978M  79% -\n",
        "",
        0,
    );
}

/// The text suite's `df-file`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_file() {
    check(
        "df-file",
        &["/dev"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks  Used Available Use% Mounted on\ntmpfs              65536     0     65536   0% /dev\n",
        "",
        0,
    );
}

/// The text suite's `df-multi-operand`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_multi_operand() {
    check(
        "df-multi-operand",
        &["/dev", "/dev/pts"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks  Used Available Use% Mounted on\ntmpfs              65536     0     65536   0% /dev\ndevpts                 0     0         0    - /dev/pts\n",
        "",
        0,
    );
}

/// The text suite's `df-file-fields`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_file_fields() {
    check(
        "df-file-fields",
        &["--output=source,target,file", "/dev"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Mounted on File\ntmpfs          /dev       /dev\n",
        "",
        0,
    );
}

/// The errors suite's `df-err-missing-file`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_missing_file() {
    check(
        "df-err-missing-file",
        &["nope"],
        &[],
        "",
        "df: nope: No such file or directory\n",
        1,
    );
}

/// The errors suite's `df-err-missing-two`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_missing_two() {
    check(
        "df-err-missing-two",
        &["nope", "nope2", "nope3"],
        &[],
        "",
        "df: nope: No such file or directory\ndf: nope2: No such file or directory\ndf: nope3: No such file or directory\n",
        1,
    );
}

/// The errors suite's `df-err-empty-name`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_empty_name() {
    check(
        "df-err-empty-name",
        &[""],
        &[],
        "",
        "df: '': No such file or directory\n",
        1,
    );
}

/// The errors suite's `df-err-dash-operand`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_dash_operand() {
    check(
        "df-err-dash-operand",
        &["-"],
        &[],
        "",
        "df: -: No such file or directory\n",
        1,
    );
}

/// The errors suite's `df-err-usage`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_usage() {
    check(
        "df-err-usage",
        &["--bogus"],
        &[],
        "",
        "df: unrecognized option '--bogus'\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-usage-field`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_usage_field() {
    check(
        "df-err-usage-field",
        &["--output=source,nope"],
        &[],
        "",
        "df: option --output: field ‘nope’ unknown\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-usage-field-twice`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_usage_field_twice() {
    check(
        "df-err-usage-field-twice",
        &["--output=target,source,target"],
        &[],
        "",
        "df: option --output: field ‘target’ used more than once\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-usage-block`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_usage_block() {
    check(
        "df-err-usage-block",
        &["-B", "1fb"],
        &[],
        "",
        "df: invalid suffix in -B argument '1fb'\n",
        1,
    );
}

/// The errors suite's `df-err-usage-block-zero`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_usage_block_zero() {
    check(
        "df-err-usage-block-zero",
        &["--block-size=0"],
        &[],
        "",
        "df: invalid --block-size argument '0'\n",
        1,
    );
}

/// The errors suite's `df-err-conflict-i`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_conflict_i() {
    check(
        "df-err-conflict-i",
        &["--output=source", "-i"],
        &[],
        "",
        "df: options -i and --output are mutually exclusive\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-conflict-t`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_conflict_t() {
    check(
        "df-err-conflict-t",
        &["-T", "--output=source"],
        &[],
        "",
        "df: options -T and --output are mutually exclusive\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-block`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_block() {
    check(
        "df-err-order-block",
        &["-B", "x", "-Q"],
        &[],
        "",
        "df: invalid -B argument 'x'\n",
        1,
    );
}

/// The errors suite's `df-err-order-block-long`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_block_long() {
    check(
        "df-err-order-block-long",
        &["--block-size=1fb", "--t", "x"],
        &[],
        "",
        "df: invalid suffix in --block-size argument '1fb'\n",
        1,
    );
}

/// The errors suite's `df-err-order-field`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_field() {
    check(
        "df-err-order-field",
        &["--output=bad", "-Q"],
        &[],
        "",
        "df: option --output: field ‘bad’ unknown\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-field-twice`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_field_twice() {
    check(
        "df-err-order-field-twice",
        &["--output=target,target", "--bogus"],
        &[],
        "",
        "df: option --output: field ‘target’ used more than once\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-mutual`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_mutual() {
    check(
        "df-err-order-mutual",
        &["-i", "--output=source", "-Q"],
        &[],
        "",
        "df: options -i and --output are mutually exclusive\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-both-values`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_both_values() {
    check(
        "df-err-order-both-values",
        &["--output=bad", "-B", "x"],
        &[],
        "",
        "df: option --output: field ‘bad’ unknown\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-type-then-getopt`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_type_then_getopt() {
    check(
        "df-err-order-type-then-getopt",
        &["-t", "ext4", "-x", "ext4", "-Q"],
        &[],
        "",
        "df: invalid option -- 'Q'\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-order-sync-then-getopt`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_sync_then_getopt() {
    check(
        "df-err-order-sync-then-getopt",
        &["--sync", "-Q"],
        &[],
        "",
        "df: invalid option -- 'Q'\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The errors suite's `df-err-type-both`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_type_both() {
    check(
        "df-err-type-both",
        &["-t", "ext4", "-x", "ext4"],
        &[],
        "",
        "df: file system type ‘ext4’ both selected and excluded\n",
        1,
    );
}

/// The errors suite's `df-err-no-fs`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_no_fs() {
    check(
        "df-err-no-fs",
        &["-t", "nosuchtype"],
        &[],
        "",
        "df: no file systems processed\n",
        1,
    );
}

/// The errors suite's `df-err-value-b-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_value_b_hyphen() {
    check(
        "df-err-value-b-hyphen",
        &["-B", "-1", "/"],
        &[],
        "",
        "df: invalid -B argument '-1'\n",
        1,
    );
}

/// The errors suite's `df-err-value-t-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_value_t_hyphen() {
    check(
        "df-err-value-t-hyphen",
        &["-t", "-x"],
        &[],
        "",
        "df: no file systems processed\n",
        1,
    );
}

/// The errors suite's `df-err-value-block-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_value_block_hyphen() {
    check(
        "df-err-value-block-hyphen",
        &["--block-size=-1"],
        &[],
        "",
        "df: invalid --block-size argument '-1'\n",
        1,
    );
}

/// The errors suite's `df-err-order-value-b-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_err_order_value_b_hyphen() {
    check(
        "df-err-order-value-b-hyphen",
        &["-B", "-1", "-Q"],
        &[],
        "",
        "df: invalid -B argument '-1'\n",
        1,
    );
}

/// The edge suite's `df-edge-sync`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_sync() {
    check(
        "df-edge-sync",
        &["--sync"],
        &[],
        "",
        "df: option '--sync' is not supported by gvnix yet\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The edge suite's `df-edge-no-sync`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_no_sync() {
    check(
        "df-edge-no-sync",
        &["--no-sync"],
        &[],
        "",
        "df: option '--no-sync' is not supported by gvnix yet\nTry 'df --help' for more information.\n",
        1,
    );
}

/// The edge suite's `df-edge-operand-then-table`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_operand_then_table() {
    check(
        "df-edge-operand-then-table",
        &["--output=source,target", "nope", "/dev"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Mounted on\ntmpfs          /dev\n",
        "df: nope: No such file or directory\n",
        1,
    );
}

/// The edge suite's `df-edge-table-paths`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_table_paths() {
    check(
        "df-edge-table-paths",
        &["-a", "--output=source,target"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo-weird"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Mounted on\n/dev/sdf1      /mnt/a b\n/dev/sdg1      /mnt/c?d\n/dev/sdj1      /mnt/next\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-gone-mount`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_gone_mount() {
    check(
        "df-edge-gone-mount",
        &["-a", "-t", "ext4", "--output=source,target,size,pcent"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs-partial"),
        ],
        "Filesystem     Mounted on     1K-blocks Use%\n/dev/sda1      /                      -    -\n/dev/sda1      /home                  -    -\n/dev/sdb1      /mnt/empty             0    -\n/dev/sdc1      /opt                8000  53%\n/dev/sdc9      /opt                8000  53%\n/dev/sde1      /media/My Disk      4000  50%\n/dev/sdd1      /mnt/data          16000  98%\n/dev/sdd1      /mnt/srv           16000  98%\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-dummy-hidden`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_hidden() {
    check(
        "df-edge-dummy-hidden",
        &["--output=source,fstype,target"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type  Mounted on\n/dev/sda1      ext4  /\ntmpfs          tmpfs /dev\nserver:/export nfs4  /mnt/nfs\n/dev/sdc9      ext4  /opt\n/dev/sde1      ext4  /media/My Disk\n/dev/sdd1      ext4  /mnt/srv\nserver:/one    nfs   /mnt/a\nserver:/two    nfs   /mnt/b\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-dummy-shown`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_shown() {
    check(
        "df-edge-dummy-shown",
        &["-a", "--output=source,fstype,target"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type     Mounted on\n/dev/sda1      ext4     /\n/dev/sda1      ext4     /home\ntmpfs          tmpfs    /dev\ndevpts         devpts   /dev/pts\nproc           proc     /proc\nsysfs          sysfs    /sys\nserver:/export nfs4     /mnt/nfs\n/dev/sdb1      ext4     /mnt/empty\n/dev/sdc1      ext4     /opt\n/dev/sdc9      ext4     /opt\nnone           none     /mnt/bind\n/dev/sde1      ext4     /media/My Disk\n/dev/sdd1      ext4     /mnt/data\n/dev/sdd1      ext4     /mnt/srv\nsysfs          sysfs    /sys/masked\nserver:/one    nfs      /mnt/a\nserver:/two    nfs      /mnt/b\nudev           devtmpfs /run/udev\n/dev/loop77    squashfs /dev/shm\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-dummy-type`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_type() {
    check(
        "df-edge-dummy-type",
        &["-t", "devtmpfs"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "",
        "df: no file systems processed\n",
        1,
    );
}

/// The edge suite's `df-edge-dummy-type-squashfs`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_type_squashfs() {
    check(
        "df-edge-dummy-type-squashfs",
        &["-t", "squashfs"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "",
        "df: no file systems processed\n",
        1,
    );
}

/// The edge suite's `df-edge-dummy-file`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_file() {
    check(
        "df-edge-dummy-file",
        &["/run/udev"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks  Used Available Use% Mounted on\nudev               65536     0     65536   0% /run/udev\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-dummy-file-squashfs`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_dummy_file_squashfs() {
    check(
        "df-edge-dummy-file-squashfs",
        &["/dev/shm"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks  Used Available Use% Mounted on\n/dev/loop77         8000  8000         0 100% /dev/shm\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-value-x-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_value_x_hyphen() {
    check(
        "df-edge-value-x-hyphen",
        &["-x", "-t"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     1K-blocks    Used Available Use% Mounted on\n/dev/sda1        4000000 2800000    800000  78% /\ntmpfs              65536       0     65536   0% /dev\nserver:/export   1024000  768000    128000  86% /mnt/nfs\n/dev/sdc9           8000    4000      3600  53% /opt\n/dev/sde1           4000    1952      1952  50% /media/My Disk\n/dev/sdd1          16000   15600       400  98% /mnt/srv\nserver:/one         4000    2400      1200  67% /mnt/a\nserver:/two         4000    2400      1200  67% /mnt/b\n",
        "",
        0,
    );
}

/// The edge suite's `df-edge-value-output-hyphen`, in process.
#[test]
#[allow(non_snake_case)] // the case id, with `-` for `_`
fn df_edge_value_output_hyphen() {
    check(
        "df-edge-value-output-hyphen",
        &["--output", "-h"],
        &[
            ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ],
        "Filesystem     Type  Inodes IUsed IFree IUse%  Size  Used Avail Use% File Mounted on\n/dev/sda1      ext4     64K  5.5K   59K    9%  3.9G  2.7G  782M  78% -    /\ntmpfs          tmpfs    98K     1   98K    1%   64M     0   64M   0% -    /dev\nserver:/export nfs4     500   100   400   20% 1000M  750M  125M  86% -    /mnt/nfs\n/dev/sdc9      ext4     100    50    50   50%  7.9M  4.0M  3.6M  53% -    /opt\n/dev/sde1      ext4      64    32    32   50%  4.0M  2.0M  2.0M  50% -    /media/My Disk\n/dev/sdd1      ext4      80    72     8   90%   16M   16M  400K  98% -    /mnt/srv\nserver:/one    nfs       20    10    10   50%  4.0M  2.4M  1.2M  67% -    /mnt/a\nserver:/two    nfs       20    10    10   50%  4.0M  2.4M  1.2M  67% -    /mnt/b\n",
        "",
        0,
    );
}

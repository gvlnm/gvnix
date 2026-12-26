//! The shared process schema (M5.5, api-0.82; docs/03 §8.5): the rows of `ps`, `pgrep` and
//! `pkill`'s matcher. Read them with [`RunCtx::processes`](crate::RunCtx::processes).
//!
//! The environment is never a field (it holds secrets). `tags` is reserved for proctags
//! (docs/proctags §13) and absent until then.

use crate::{ProcInfo, Snapshot};
use gvnix_core::Value;

crate::define_schema! {
    pub PROCESS = "proc.process" @ 1 {
        pid      : U64  [Free]   "process id",
        ppid     : U64  [Free]   "parent's process id",
        pgid     : U64  [Free]   "process group id" ; platforms = UNIX,
        sid      : U64  [Free]   "session id",
        tty      : Str  [Free]   "controlling terminal (`pts/0`), null without one" ; platforms = UNIX,
        tpgid    : I64  [Free]   "the terminal's foreground process group, -1 without one" ; platforms = UNIX,
        uid      : U64  [Free]   "real user id",
        user     : Str  [Lookup] "real user's name, the number when it has none",
        gid      : U64  [Free]   "real group id" ; platforms = UNIX,
        group    : Str  [Lookup] "real group's name, the number when it has none" ; platforms = UNIX,
        euid     : U64  [Free]   "effective user id",
        state    : Str  [Free]   "R running, S sleeping, D disk wait, Z zombie, T stopped, I idle, …" ; platforms = UNIX,
        nice     : I64  [Free]   "nice value" ; platforms = UNIX,
        priority : I64  [Free]   "kernel priority (`stat` field 18)",
        threads  : U64  [Free]   "number of threads",
        vsz      : U64  [Free]   "virtual size, bytes",
        rss      : U64  [Free]   "resident set, bytes",
        pcpu     : F64  [Free]   "CPU time over time since start, percent (procps %CPU)",
        pmem     : F64  [Free]   "resident set over physical memory, percent (procps %MEM)",
        start    : Time [Free]   "when it started",
        cputime  : Dur  [Free]   "user + system CPU time",
        comm     : Str  [Free]   "command name (at most 15 bytes, the kernel's)",
        args     : List [Free]   "command line; empty for kernel threads",
        exe      : Path [Stat]   "executable; null when it cannot be read (another user's)",
        cwd      : Path [Stat]   "working directory; null when it cannot be read" ; platforms = UNIX,
        flags    : U64  [Free]   "kernel PF_* flags (`ps -l` F)" ; platforms = UNIX,
        psr      : U64  [Free]   "CPU it last ran on (`ps -F` PSR)" ; platforms = LINUX,
        wchan    : Str  [Stat]   "kernel function it waits in; empty when running, null when unreadable" ; platforms = LINUX,
        euser    : Str  [Lookup] "effective user's name (procps `user`), the number when it has none",
        egid     : U64  [Free]   "effective group id" ; platforms = UNIX,
        egroup   : Str  [Lookup] "effective group's name (procps `group`), the number when it has none" ; platforms = UNIX,
        policy   : U64  [Free]   "scheduling policy (0 normal, 1 FIFO, 2 RR, 3 batch, 5 idle), null when unknown" ; platforms = UNIX,
        locked   : U64  [Free]   "locked memory, bytes (`VmLck`)" ; platforms = UNIX,
    }
}

/// procps's name of a terminal device (`dev_to_tty` without the `/dev` scan): `pts/N` for
/// Unix98 ptys (majors 136-143), `ttyN` and `ttySN` for the virtual consoles and serial
/// ports (major 4), `tty` and `console` (major 5). Others are `MAJOR,MINOR`. On macOS (whose
/// ps shows them so): `ttysNNN` for its ptys (major 16), `console` (major 0).
pub fn tty_name(major: u32, minor: u32) -> String {
    if cfg!(target_os = "macos") {
        return match major {
            16 => format!("ttys{minor:03}"),
            0 if minor == 0 => "console".into(),
            _ => format!("{major},{minor}"),
        };
    }
    match major {
        136..=143 => format!("pts/{}", (major - 136) * 256 + minor),
        4 if minor < 64 => format!("tty{minor}"),
        4 => format!("ttyS{}", minor - 64),
        5 if minor == 0 => "tty".into(),
        5 if minor == 1 => "console".into(),
        _ => format!("{major},{minor}"),
    }
}

/// The names of a process's ids (the Lookup fields): `None` for one not looked up, which
/// is `Absent`; `Some(None)` for an id without a name, which shows the number.
#[derive(Clone, Debug, Default)]
pub struct Names {
    pub user: Option<Option<String>>,
    pub group: Option<Option<String>>,
    pub euser: Option<Option<String>>,
    pub egroup: Option<Option<String>>,
}

/// The values of `p` in [`PROCESS`]'s field order.
pub fn process_values(s: &Snapshot, p: &ProcInfo, names: &Names) -> Vec<Value> {
    let str_v = |t: &str| Value::Str(t.into());
    let os = |o: &std::ffi::OsStr| match o.to_str() {
        Some(t) => Value::Str(t.into()),
        None => Value::Bytes(o.as_encoded_bytes().into()),
    };
    let path = |o: &Option<std::path::PathBuf>| match o {
        Some(p) => os(p.as_os_str()),
        None => Value::Null,
    };
    let name = |n: &Option<Option<String>>, id: u32| match n {
        Some(Some(t)) => str_v(t),
        Some(None) if id == u32::MAX => Value::Null,
        Some(None) => str_v(&id.to_string()),
        None => Value::Absent,
    };
    // Windows names no user to somebody who may not ask (`(uid_t)-1`)
    let id = |n: u32| match n {
        u32::MAX => Value::Null,
        n => Value::U64(n.into()),
    };
    let (user, group) = (name(&names.user, p.uid), name(&names.group, p.gid));
    vec![
        Value::U64(p.pid.into()),
        Value::U64(p.ppid.into()),
        Value::U64(p.pgid.into()),
        Value::U64(p.sid.into()),
        p.tty.map_or(Value::Null, |(a, b)| str_v(&tty_name(a, b))),
        Value::I64(p.tpgid),
        id(p.uid),
        user,
        id(p.gid),
        group,
        id(p.euid),
        str_v(&p.state.to_string()),
        Value::I64(p.nice),
        Value::I64(p.priority),
        Value::U64(p.threads.max(0) as u64),
        Value::U64(p.vsz),
        Value::U64(p.rss),
        Value::F64(s.pcpu(p)),
        Value::F64(s.pmem(p)),
        Value::Time(s.start_ns(p)),
        Value::Dur(s.cputime_ns(p) as i64),
        str_v(&p.comm),
        Value::List(p.args.iter().map(|a| os(a)).collect()),
        path(&p.exe),
        path(&p.cwd),
        Value::U64(p.flags.into()),
        p.processor.map_or(Value::Null, |c| Value::U64(c.into())),
        p.wchan.as_deref().map_or(Value::Null, str_v),
        name(&names.euser, p.euid),
        id(p.egid),
        name(&names.egroup, p.egid),
        p.policy.map_or(Value::Null, |v| Value::U64(v.into())),
        Value::U64(p.locked),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_core::{FieldCost, LogicalType};

    #[test]
    fn the_schema_is_docs_03s_table() {
        let s = PROCESS::schema();
        assert_eq!(s.id.to_string(), "proc.process@1");
        let names: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
        assert_eq!(
            names,
            [
                "pid", "ppid", "pgid", "sid", "tty", "tpgid", "uid", "user", "gid", "group",
                "euid", "state", "nice", "priority", "threads", "vsz", "rss", "pcpu", "pmem",
                "start", "cputime", "comm", "args", "exe", "cwd", "flags", "psr", "wchan", "euser",
                "egid", "egroup", "policy", "locked"
            ]
        );
        let cost = |n: &str| s.fields.iter().find(|f| f.path.as_ref() == n).unwrap().cost;
        assert_eq!(cost("user"), FieldCost::Lookup);
        assert_eq!(cost("exe"), FieldCost::Stat);
        assert_eq!(cost("pid"), FieldCost::Free);
        let ty = |n: &str| s.fields.iter().find(|f| f.path.as_ref() == n).unwrap().ty;
        assert_eq!(
            (ty("start"), ty("cputime"), ty("args")),
            (LogicalType::Time, LogicalType::Dur, LogicalType::List)
        );
        assert!(!names.contains(&"env") && !names.contains(&"tags"));
    }

    #[test]
    fn terminal_names_as_procps() {
        assert_eq!(tty_name(136, 0), "pts/0");
        assert_eq!(tty_name(137, 3), "pts/259");
        assert_eq!(tty_name(4, 1), "tty1");
        assert_eq!(tty_name(4, 64), "ttyS0");
        assert_eq!(tty_name(5, 1), "console");
    }

    #[test]
    fn values_follow_the_field_order() {
        let snap = Snapshot {
            ticks: 100,
            boot_secs: 1_000,
            uptime: 50.0,
            mem_total: 1 << 30,
            procs: vec![],
            pid_max: 32_768,
            page_size: 4096,
        };
        let p = ProcInfo {
            pid: 7,
            ppid: 1,
            uid: 1000,
            gid: 1000,
            state: 'S',
            tty: Some((136, 2)),
            start_ticks: 1_000,
            cpu_ticks: 200,
            rss: 1 << 20,
            comm: "x".into(),
            ..Default::default()
        };
        let names = Names {
            user: Some(Some("me".into())),
            group: Some(None),
            ..Default::default()
        };
        let v = process_values(&snap, &p, &names);
        assert_eq!(v.len(), PROCESS::schema().fields.len());
        assert_eq!(v[0], Value::U64(7));
        assert_eq!(v[4], Value::Str("pts/2".into()));
        assert_eq!(
            (v[7].clone(), v[9].clone()),
            (Value::Str("me".into()), Value::Str("1000".into()))
        );
        assert_eq!(v[17], Value::F64(5.0)); // 2 s of CPU over 40 s
        assert_eq!(v[19], Value::Time(1_010_000_000_000));
        assert_eq!(v[23], Value::Null);
        let v = process_values(&snap, &p, &Names::default());
        assert_eq!(v[7], Value::Absent);
    }
}

//! Output schema, presence mask and lowering (spec card §4). Pure: no I/O.

use crate::args::NetstatArgs;
use gvnix_applet_api::net::SOCKET;
use gvnix_applet_api::prelude::*;

/// The rows are `net.socket@1`, in `netstat.read`'s order. Present are the fields netstat's
/// table prints and the fields a query names; the owner Lookup fields ride along only with
/// `-p`, because each is another pass over `/proc`.
pub fn describe(
    a: &NetstatArgs,
    _: &[Arc<Schema>],
    req: &Requirements,
    _: &PlanCtx,
) -> Result<Described, PlanError> {
    let names = present_fields(a, req);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    Ok(Described::rows(crate::schema::with_present(&names)?)
        .lowering(lowering(a))
        .supports(Supports {
            projection_pushdown: true,
            filter_pushdown: FilterSupport::None,
        })
        .build())
}

/// The text's columns, in schema order: `net.socket@1`'s, minus the fields no flag asked
/// for. A mode other than the socket listing, `-h`/`-V` and a bad family print no table, so
/// the mask is the whole schema and the core checks any query before `run()` answers.
pub fn present_fields(a: &NetstatArgs, req: &Requirements) -> Vec<String> {
    let s = SOCKET::schema();
    let asked: Vec<String> = req.fields.iter().flatten().cloned().collect();
    let all: Vec<String> = s.fields.iter().map(|f| f.path.to_string()).collect();
    if a.display.is_some() || a.af_error.is_some() || a.mode != crate::args::Mode::Sockets {
        return all;
    }
    let mut want: Vec<&str> = vec![
        "family",
        "state",
        "recv_q",
        "send_q",
        "local_addr",
        "local_port",
        "remote_addr",
        "remote_port",
        "uid",
        "inode",
    ];
    if a.show_ext() {
        want.push("user");
    }
    if a.prg {
        want.push("pid");
        want.push("program");
        want.push("fd");
    }
    if a.timers {
        want.extend(["timer", "timer_left", "retrans"]);
    }
    all.into_iter()
        .filter(|n| want.contains(&n.as_str()) || asked.iter().any(|q| q == n))
        .collect()
}

/// netstat owns the dump, its section order and its own `flag_all`/`flag_lst` filters: those
/// are netstat's tests on the row, not a `net.socket@1` predicate the planner could push
/// (the `ss`/`ps` precedent, api-0.80).
fn lowering(_: &NetstatArgs) -> PlanFragment {
    PlanFragment::opaque()
}

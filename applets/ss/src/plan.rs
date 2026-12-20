//! Output schema, presence mask and lowering (spec card \u00a74). Pure: no I/O.

use crate::args::SsArgs;
use gvnix_applet_api::net::SOCKET;
use gvnix_applet_api::prelude::*;

/// The rows are `net.socket@1`. Present are the fields ss's text prints and the fields a
/// query names (projection pushdown); the Lookup fields ride along only when something asked
/// for them, because each is another pass over `/proc`. With a syntax error pending the mask
/// is the whole table, so the core checks the query before `run()` prints ss's error (the
/// `ps` precedent, api-0.80/0.81).
pub fn describe(
    a: &SsArgs,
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

/// The text's columns, in schema order: `net.socket@1`'s, minus the Lookup fields the flags
/// did not ask for.
pub fn present_fields(a: &SsArgs, req: &Requirements) -> Vec<String> {
    let s = SOCKET::schema();
    let asked: Vec<String> = req.fields.iter().flatten().cloned().collect();
    let all: Vec<&str> = s.fields.iter().map(|f| f.path.as_ref()).collect();
    if a.error.is_some() || a.display.is_some() {
        return all.iter().map(|s| s.to_string()).collect();
    }
    let mut text: Vec<&str> = vec![
        "netid",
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
    if a.netid_column() {
        text.retain(|f| *f != "netid");
        text.insert(0, "netid");
    } else {
        text.retain(|f| *f != "netid");
    }
    if !a.state_column() {
        text.retain(|f| *f != "state");
    }
    if a.show_details > 0 {
        text.extend(["iface", "user", "cookie", "peer_inode", "v6only"]);
    }
    if a.show_processes > 0 {
        text.extend(["pid", "program", "fd", "users"]);
    }
    if a.show_options {
        text.extend(["timer", "timer_left", "retrans"]);
    }
    if a.show_tcpinfo {
        text.extend([
            "congestion",
            "rtt",
            "rttvar",
            "cwnd",
            "bytes_sent",
            "bytes_received",
        ]);
    }
    if a.show_mem || a.show_tcpinfo {
        text.extend(["rmem", "rcvbuf", "wmem", "sndbuf", "drops"]);
    }
    let want = text;
    all.into_iter()
        .filter(|n| want.contains(n) || asked.iter().any(|q| q == n) || detail_asked(a, n, &asked))
        .map(|s| s.to_string())
        .collect()
}

/// A detail field is present when a query names it, and its lookups then come along.
fn detail_asked(a: &SsArgs, name: &str, asked: &[String]) -> bool {
    let _ = (a, name, asked);
    false
}

/// ss owns the dump, its order and its own filter words: the state and port filters are
/// ss's `SockWant` and its own scan, not the plan's, so the fragment is opaque (the `ps`
/// precedent). A core-side filter for `sport = :22` would need `net.socket@1` predicates the
/// planner has no use for yet: CONTRACT_REQUEST.md.
fn lowering(_: &SsArgs) -> PlanFragment {
    PlanFragment::opaque()
}

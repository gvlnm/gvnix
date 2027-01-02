use gvnix_applet_api::prelude::*;

/// Every row of the spec card's Actions table (§5).
pub static MANIFEST: &[ActionDef] = &[
    ActionDef {
        name: "curl.connect",
        class: ActionClass::Net,
        doc: "always",
    },
    ActionDef {
        name: "curl.write",
        class: ActionClass::Write,
        doc: "-o, -O",
    },
    ActionDef {
        name: "curl.read",
        class: ActionClass::Read,
        doc: "-d @FILE, --cacert, -w @FILE",
    },
    ActionDef {
        name: "curl.secret",
        class: ActionClass::Read,
        doc: "-u, --oauth2-bearer, {@cred:…}",
    },
];

/// The actions of this invocation (§5): `curl.connect` names each URL's host (the core's
/// `net.connect` then checks every resolved address at run time); files read or written
/// are paths of `curl.read`/`curl.write`; a credential reference is `curl.secret`.
pub fn actions(a: &crate::args::CurlArgs, _: &PlanCtx) -> Vec<Action> {
    let mut v = Vec::new();
    for u in &a.urls {
        let host = match crate::url::Url::parse(u) {
            Ok(p) => p.host,
            // it goes into the audit log: no query, no login
            Err(_) => {
                let u = u.split('?').next().unwrap_or("");
                u.rsplit('@').next().unwrap_or("").to_string()
            }
        };
        v.push(Action::new("curl.connect").resource(Resource::Host(host)));
    }
    let mut outs: Vec<OsString> = a.outputs.iter().filter(|p| *p != "-").cloned().collect();
    if a.remote_name {
        for u in a.urls.iter().skip(a.outputs.len()) {
            if let Some(n) = crate::url::Url::parse(u)
                .ok()
                .and_then(|p| p.remote_name().map(OsString::from))
            {
                outs.push(n);
            }
        }
    }
    if !outs.is_empty() {
        v.push(Action::new("curl.write").paths(&outs));
    }
    let mut ins: Vec<OsString> = Vec::new();
    for d in &a.data {
        if let crate::args::Data::File { path, .. } = d {
            ins.push(path.clone());
        }
    }
    ins.extend(a.cacert.iter().cloned());
    if let Some(f) = a.write_out.as_deref().and_then(|w| w.strip_prefix('@')) {
        ins.push(f.into());
    }
    if !ins.is_empty() {
        v.push(Action::new("curl.read").paths(&ins));
    }
    let header_ref = a.headers.iter().any(|h| h.contains("{@cred:"));
    let cred = |o: &Option<String>| o.as_deref().is_some_and(|s| s.starts_with("@cred:"));
    if cred(&a.user) || cred(&a.bearer) || header_ref {
        v.push(Action::new("curl.secret"));
    }
    v
}

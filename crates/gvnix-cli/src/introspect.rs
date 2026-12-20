//! `gvnix --gvnix-introspect [NAME…]`: machine-readable applet metadata for `xtask`
//! (catalog-check, lint-applet reserved-option check, G0 metadata, G11 docs).

use gvnix_applet_api::{DynApplet, find, registered};
use serde_json::{Value, json};

pub fn json(names: &[String]) -> Result<String, String> {
    let applets: Vec<&'static dyn DynApplet> = if names.is_empty() {
        registered()
    } else {
        names
            .iter()
            .map(|n| find(n).ok_or_else(|| format!("unknown applet '{n}'")))
            .collect::<Result<_, _>>()?
    };
    let v: Vec<Value> = applets.into_iter().map(applet).collect();
    serde_json::to_string_pretty(&v).map_err(|e| e.to_string())
}

fn applet(a: &'static dyn DynApplet) -> Value {
    let m = a.meta();
    let cmd = a.command();
    let options: Vec<Value> = cmd
        .get_arguments()
        .map(|arg| {
            json!({
                "id": arg.get_id().as_str(),
                "long": arg.get_long(),
                "short": arg.get_short().map(|c| c.to_string()),
                "aliases": arg.get_all_aliases().unwrap_or_default(),
                "short_aliases": arg.get_all_short_aliases().unwrap_or_default()
                    .into_iter().map(|c| c.to_string()).collect::<Vec<_>>(),
                "positional": arg.is_positional(),
                "help": arg.get_help().map(|h| h.to_string()),
            })
        })
        .collect();
    let manifest: Vec<Value> = a
        .manifest()
        .iter()
        .map(|d| json!({ "name": d.name, "class": format!("{:?}", d.class), "doc": d.doc }))
        .collect();
    json!({
        "name": m.name,
        "version": m.version,
        // api-0.137 (08 §2): what `NAME --version` prints; G11 compares
        "version_text": gvnix_applet_api::version_text(m),
        "gnu_ref": m.gnu_ref,
        "upstream": m.upstream,
        "kind": format!("{:?}", m.kind),
        "input": format!("{:?}", m.input),
        "platforms": m.platforms.names(),
        "bounded_memory": m.bounded_memory,
        "inputs": m.inputs,
        "outputs": m.outputs,
        "options": options,
        "claimed_options": a.claimed_options(),
        "manifest": manifest,
    })
}

//! The database of the package `file-rules`: libmagic's rules, as the crate `magic-db` has them,
//! mended, and those in `rules/` here. The same rules give the same bytes.

#![cfg(target_os = "linux")]

use ciborium::Value;
use pure_magic::{MagicDb, MagicSource};
use std::error::Error;
use std::path::Path;

fn database() -> Result<MagicDb, Box<dyn Error>> {
    let mut v = Value::serialized(&magic_db::load()?)?;
    mend(&mut v)?;
    let mut db: MagicDb = v.deserialized()?;
    let ours = Path::new(env!("CARGO_MANIFEST_DIR")).join("rules/gvnix");
    db.load(MagicSource::open(ours)?);
    db.verify()?;
    Ok(db)
}

fn get<'v>(v: &'v mut Value, key: &str) -> Option<&'v mut Value> {
    let m = v.as_map_mut()?;
    m.iter_mut()
        .find(|(k, _)| k.as_text() == Some(key))
        .map(|(_, v)| v)
}

/// The rules as data: what is wrong in them for us is put right here. Each of these must find
/// what it is about, so the next version of `magic-db` is looked at again.
fn mend(db: &mut Value) -> Result<(), String> {
    let mut zeros = 0;
    fill_zeros(db, &mut zeros);

    let rules = get(db, "rules")
        .and_then(Value::as_array_mut)
        .ok_or("no rules")?;
    // `#set -e` in a shell script is no Typst, and "no line that starts with something else" is
    // always true for `pure-magic`: rules/gvnix has both types in another way
    let before = rules.len();
    rules.retain_mut(|r| !(is_of(r, "c-lang", 111) || is_of(r, "fortran", 6)));
    let dropped = before - rules.len();

    let (mut wasm, mut names) = (0, 0);
    for r in rules.iter_mut() {
        if is_of(r, "webassembly", 13)
            && let Some(m) = get(r, "entries").and_then(|e| get(e, "mimetype"))
        {
            *m = Value::Text("application/wasm".into());
            wasm += 1;
        }
    }
    // the first name of a TrueType font: read from the wrong place by `pure-magic`
    each_rule(db, &mut |r| {
        if source(r) == Some("fonts")
            && let Some(e) = get(r, "entries")
        {
            drop_child(e, 360, &mut names);
        }
    });
    if zeros == 0 || dropped != 2 || wasm != 1 || names == 0 {
        return Err(format!(
            "the rules have changed: {zeros} zeros, {dropped} dropped, {wasm} wasm, {names} names"
        ));
    }
    Ok(())
}

/// `%08x`: zeros in front, not spaces.
fn fill_zeros(v: &mut Value, n: &mut usize) {
    match v {
        Value::Map(m) => {
            let zero = m
                .iter()
                .any(|(k, v)| k.as_text() == Some("zero") && *v == Value::Bool(true));
            for (k, v) in m {
                if zero && k.as_text() == Some("fill") {
                    *v = Value::Text("0".into());
                    *n += 1;
                } else {
                    fill_zeros(v, n);
                }
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| fill_zeros(v, n)),
        _ => {}
    }
}

fn source(rule: &mut Value) -> Option<&str> {
    get(rule, "source")?.as_text()
}

fn line(entry: &mut Value) -> Option<i128> {
    get(get(entry, "entry")?, "line")?
        .as_integer()
        .map(i128::from)
}

/// Whether `rule` is the one on this line of this file of libmagic's.
fn is_of(rule: &mut Value, file: &str, at: i128) -> bool {
    source(rule) == Some(file) && get(rule, "entries").and_then(line) == Some(at)
}

/// Every rule, also those that others use by name.
fn each_rule(db: &mut Value, f: &mut dyn FnMut(&mut Value)) {
    if let Some(a) = get(db, "rules").and_then(Value::as_array_mut) {
        a.iter_mut().for_each(&mut *f);
    }
    if let Some(m) = get(db, "dependencies").and_then(Value::as_map_mut) {
        m.iter_mut().filter_map(|(_, d)| get(d, "rule")).for_each(f);
    }
}

fn drop_child(entry: &mut Value, at: i128, n: &mut usize) {
    let Some(c) = get(entry, "children").and_then(Value::as_array_mut) else {
        return;
    };
    let before = c.len();
    c.retain_mut(|c| line(c) != Some(at));
    *n += before - c.len();
    c.iter_mut().for_each(|c| drop_child(c, at, n));
}

/// The file `data/magic.db`.
pub fn make() -> Result<Vec<u8>, Box<dyn Error>> {
    let mut b = Vec::new();
    database()?.serialize(&mut b)?;
    Ok(b)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_same_bytes() {
        let b = super::make().unwrap();
        assert!(b.len() > 100_000 && b == super::make().unwrap());
    }
}

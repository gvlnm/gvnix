//! Making packages and the list of a release (`cargo xtask packages`, the tests).

use crate::format::{
    self, Entry, Limits, List, Package, SIG, SUMS, Signed, Sums, VERSION, YML, file_name, folder,
    sha256,
};
use gvnix_sign::{PublicKey, Purpose};
use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

/// Who signs.
#[derive(Clone, Copy)]
pub struct Signer<'a> {
    /// PKCS#8.
    pub key: &'a [u8],
    pub id: &'a str,
}

impl std::fmt::Debug for Signer<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Signer({})", self.id)
    }
}

impl Signer<'_> {
    pub fn sign(&self, data: &[u8]) -> Result<String, String> {
        gvnix_sign::sign(Purpose::PACKAGES, self.key, self.id, data)
    }
}

/// A packed package.
#[derive(Clone, Debug)]
pub struct Made {
    pub file_name: String,
    pub bytes: Vec<u8>,
    pub entry: Entry,
}

/// The package from the files in `dir` (`package.yml`, `LICENSE`, `README`, `bin/`, `data/`):
/// the same files always give the same bytes.
pub fn package(dir: &Path, s: Signer<'_>) -> Result<Made, String> {
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    format::walk(dir, "", 0, &mut |rel, p| {
        if ![SUMS, SIG].contains(&rel) {
            let b = std::fs::read(p).map_err(|e| format!("{rel}: {e}"))?;
            files.insert(rel.to_string(), b);
        }
        Ok(())
    })?;
    if !files.contains_key("README") {
        return Err("README is missing".into());
    }
    let yml = files.get(YML).ok_or_else(|| format!("{YML} is missing"))?;
    let yml = String::from_utf8(yml.clone()).map_err(|_| format!("{YML}: not UTF-8"))?;
    let p = Package::parse(&yml)?;
    if p.version != VERSION {
        return Err(format!("{YML}: version {}, not {VERSION}", p.version));
    }
    let sums = Sums(files.iter().map(|(n, b)| (n.clone(), sha256(b))).collect());
    // the reader's rules for names
    let sums = Sums::parse(&sums.text())?.text();
    let sig = s.sign(sums.as_bytes())?;
    Signed::open(&[sums.clone(), sig.clone(), yml], &[own_key(s)?])?;
    files.insert(SUMS.into(), sums.into_bytes());
    files.insert(SIG.into(), sig.into_bytes());
    let total: u64 = files.values().map(|b| b.len() as u64).sum();
    let l = Limits::DEFAULT;
    if files.len() > l.files || total > l.total || files.values().any(|b| b.len() as u64 > l.file) {
        return Err("too many files, or too large, for a package".into());
    }
    let bytes = pack(&folder(&p.name, &p.version), &files).map_err(|e| e.to_string())?;
    Ok(Made {
        file_name: file_name(&p.name, &p.version, &p.platform),
        entry: Entry {
            size: bytes.len() as u64,
            sha256: sha256(&bytes),
            name: p.name,
            platform: p.platform,
            kind: p.kind,
            needs: p.needs,
            about: p.about,
            license: p.license,
        },
        bytes,
    })
}

/// What is signed here is checked here.
fn own_key(s: Signer<'_>) -> Result<PublicKey, String> {
    gvnix_sign::public_key(Purpose::PACKAGES, s.key, s.id)
}

fn pack(top: &str, files: &BTreeMap<String, Vec<u8>>) -> std::io::Result<Vec<u8>> {
    let gz = flate2::GzBuilder::new()
        .mtime(0)
        .write(Vec::new(), flate2::Compression::best());
    let mut t = tar::Builder::new(gz);
    t.mode(tar::HeaderMode::Deterministic);
    for (name, b) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(b.len() as u64);
        h.set_mode(if name.starts_with("bin/") {
            0o755
        } else {
            0o644
        });
        h.set_mtime(0);
        h.set_uid(0);
        h.set_gid(0);
        t.append_data(&mut h, format!("{top}/{name}"), b.as_slice())?;
    }
    let mut gz = t.into_inner()?;
    gz.flush()?;
    gz.finish()
}

/// The list of a release and its signature, for the packages in `entries`.
pub fn list(mut entries: Vec<Entry>, s: Signer<'_>) -> Result<(String, String), String> {
    entries.sort_by(|a, b| (&a.name, &a.platform).cmp(&(&b.name, &b.platform)));
    if let Some(w) = entries
        .windows(2)
        .find(|w| (&w[0].name, &w[0].platform) == (&w[1].name, &w[1].platform))
    {
        return Err(format!("{} for {}: twice", w[0].name, w[0].platform));
    }
    for e in &entries {
        for n in &e.needs {
            let there = entries
                .iter()
                .any(|o| o.name == *n && (o.platform == e.platform || o.platform == "any"));
            if !there {
                return Err(format!("{} for {} needs {n}", e.name, e.platform));
            }
        }
    }
    let l = List {
        form: 1,
        version: VERSION.into(),
        packages: entries,
    };
    let text = serde_json::to_string_pretty(&l).map_err(|e| e.to_string())? + "\n";
    let sig = s.sign(text.as_bytes())?;
    List::open(text.as_bytes(), &sig, &[own_key(s)?])?;
    Ok((text, sig))
}

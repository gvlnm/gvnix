//! The rows of `-l`, the same for every format.

use gvnix_applet_api::prelude::*;

define_schema! {
    pub PACKED = "gvnix.packed" @ 1 {
        archive     : Path [Free] "the packed file as given (`-` for the stage input)",
        name        : Path [Free] "the name of the unpacked file; with -N the stored one",
        packed_size : U64  [Free] "bytes of the packed file",
        size        : U64  [Free] "bytes when unpacked, all members together",
        ratio       : F64  [Free] "percent saved; negative when packing made it larger",
        mtime       : Time [Free] "the time of the packed file; with -N the stored one; null when there is none",
        method      : Str  [Free] "deflate, lzma2, zstd",
        members     : U64  [Free] "how many packed pieces follow each other in the file: members, streams, frames",
        crc         : Str  [Free] "gzip: the CRC-32 of the last member, in hex",
        last_size   : U64  [Free] "gzip: bytes of the last member when unpacked: what gzip prints",
        overhead    : U64  [Free] "gzip: bytes of the header and trailer of a file with one member, else 0, as gzip counts them",
        blocks      : U64  [Free] "xz: blocks, all streams together",
        skips       : U64  [Free] "zstd: frames that are not data",
        check       : Str  [Free] "xz, zstd: the kinds of checksum in the file",
    }
}

/// The plan of `-l`: the fields that were asked for, without those this format does not have
/// (`never`), and without `text_only` when nobody asked.
pub(crate) fn present(
    r: &Requirements,
    never: &[&str],
    text_only: &[&str],
) -> Result<Described, PlanError> {
    let names: Vec<&str> = PACKED
        .fields
        .iter()
        .map(|f| &*f.path)
        .filter(|n| !never.contains(n))
        .filter(|n| match &r.fields {
            Some(l) => l.iter().any(|f| f == n),
            None => r.text || !text_only.contains(n),
        })
        .collect();
    Ok(Described::rows(Arc::new(
        PACKED.with_present(&names).map_err(PlanError::new)?,
    ))
    .lowering(PlanFragment::opaque())
    .build())
}

/// What was saved of `size`, in percent (gzip's `display_ratio`).
pub(crate) fn saved(size: u64, packed: u64, overhead: u64) -> f64 {
    if size == 0 {
        return 0.0;
    }
    let saved = i128::from(size) - (i128::from(packed) - i128::from(overhead));
    100.0 * saved as f64 / size as f64
}

pub(crate) fn number(r: &RowRef<'_>, id: FieldId) -> u64 {
    match r.get(id) {
        Value::U64(n) => *n,
        _ => 0,
    }
}

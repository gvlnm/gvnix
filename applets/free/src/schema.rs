use gvnix_applet_api::prelude::*;

// `gvnix.free@1` (spec card §4): one report's rows, all numbers in bytes — procps derives
// in kB and scales each *printed* value by 1024 (free.c:117, review round 2 #4), so the
// lowering scales the derived kB fields per emitted value (the multiply wraps like C's,
// and `free --bytes` of a live system confirms procps prints exactly that conversion).
// One row per printed line, `kind` the row label:
//
// - `Mem`: MemTotal, derived_mem_used, MemFree, Shmem, Buffers+cached (+ Buffers and
//   cached separately with `-w`), MemAvailable;
// - `Swap`: SwapTotal, derived_swap_used, SwapFree;
// - `Low`/`High` (`-l`): Low/HighTotal, their used, their free;
// - `Total` (`-t`): total+swap_total, used+swap_used, free+swap_free;
// - `Comm` (`-v`): CommitLimit, Committed_AS, CommitLimit−Committed_AS (the third
//   column procps prints, signed like its `long long`: overcommit makes it negative).
//
// `used` and `free` are I64 (spec card §4, review round 1 #2): procps works in signed
// `long long` throughout, so `used` can be negative (MemAvailable > MemTotal-free paths
// and the meminfo.c fallbacks) and `Comm`'s free goes negative under overcommit; the
// U64 fields print the same wrapped bytes procps's unsigned view would.
//
// `--line` prints the same rows (its four values are the Mem and Swap rows' fields);
// the text formatter renders the one line.
define_schema! {
    pub FREE = "gvnix.free" @ 1 {
        kind        : Str  [Free] "row label: Mem, Swap, Total, Low, High or Comm",
        total       : U64  [Free] "bytes: the row's total (MemTotal / SwapTotal / total+swap_total / HighTotal / LowTotal / CommitLimit)",
        used        : I64  [Free] "bytes, signed: the row's used (derived_mem_used = MemTotal − MemAvailable, MemTotal − MemFree without it; derived_swap_used; used+swap_used; LowTotal − LowFree / HighTotal − HighFree; Committed_AS)",
        free        : I64  [Free] "bytes, signed: the row's free (MemFree / SwapFree / free+swap_free / LowFree / HighFree; on Comm, CommitLimit − Committed_AS, negative under overcommit)",
        shared      : U64  [Free] "bytes: Shmem (Mem row only)",
        buff_cache  : U64  [Free] "bytes: Buffers + Cached + SReclaimable, one column (Mem row, without -w)",
        buffers     : U64  [Free] "bytes: Buffers (Mem row, -w only)",
        cache       : U64  [Free] "bytes: Cached + SReclaimable (Mem row, -w only)",
        available   : U64  [Free] "bytes: MemAvailable, MemFree when the kernel reports none (Mem row only)",
    }
}

/// `names` present (spec card §4.1), in schema order.
pub fn with_present(names: &[&str]) -> Result<Arc<Schema>, PlanError> {
    Ok(Arc::new(
        FREE::schema().with_present(names).map_err(PlanError::new)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_presence() {
        let s = with_present(&["kind", "total"]).expect("schema");
        assert_eq!(s.id.to_string(), "gvnix.free@1");
        let names: Vec<&str> = s.present_names();
        assert_eq!(names, vec!["kind", "total"]);
    }
}

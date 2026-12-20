// Copyright © uutils contributors (MIT) — see `vendor/uutils-coreutils/LICENSE`.
//
// upstream: applets/id/src/upstream/id.rs@865a82e1a2b65981e943dc58b965521da1e19277
//           (`mget_groups`, and the job `sort_real_gid_first` does; that file is itself
//           upstream: vendor/uutils-coreutils/src/uu/id/src/id.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//           via gnulib lib/mgetgroups.c)
//
// `groups` needs the same two orders `id -G` uses, because `print_group_list` is GNU's
// shared function (`groups.c:105, 121` call it with `use_names = true`):
//
// * `mget_groups` builds the list `xgetgroups` answers for the **current process**
//   (`group-list.c:57`: `xgetgroups (nullptr, egid, &groups)` → gnulib's `mgetgroups`:
//   the id asked for first, then `getgroups()` with any element equal to the first or to
//   the one just kept dropped).
// * `sort_real_gid_first` is `print_group_list`'s own order (`group-list.c:42-77`): the
//   real gid, the effective gid when it differs, then the `xgetgroups` list without those
//   two (`:71-77` filters `groups[i] != rgid && groups[i] != egid`).
//
// What `groups` does **not** reuse from `id`: `id`'s `userspec.rs` operand parser. GNU's
// `groups` calls `getpwnam (argv[optind])` directly (`groups.c:113`) — no numeric form, no
// `+` prefix, no separator rules — so there is nothing to adapt and the look-up lives in
// `src/run.rs`. UPSTREAM.md records it.

/// The list `xgetgroups` builds for the current process: `gid` first, then `getgroups()`
/// without repeats of the first element or of the one just kept (`lib/mgetgroups.c:158-196`).
pub fn mget_groups(gid: u32, supplementary: &[u32]) -> Vec<u32> {
    let mut out = vec![gid];
    for &g in supplementary {
        if g != out[0] && Some(&g) != out.last() {
            out.push(g);
        }
    }
    out
}

/// `print_group_list`'s order (`src/group-list.c:42-77`): the real gid, then the effective
/// one when it differs, then the `xgetgroups` list without the two already printed.
pub fn sort_real_gid_first(rgid: u32, egid: u32, groups: &[u32]) -> Vec<u32> {
    let mut ordered = vec![rgid];
    if egid != rgid {
        ordered.push(egid);
    }
    for &g in groups {
        if g != rgid && g != egid {
            ordered.push(g);
        }
    }
    ordered
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The current process's list: the effective gid first, then `getgroups()` without
    /// repeats of either boundary.
    #[test]
    fn mget_groups_prepends_and_reduces() {
        assert_eq!(mget_groups(1000, &[4, 27]), vec![1000, 4, 27]);
        // a supplementary list that already starts with the effective gid: the second copy
        // is equal to the first element and goes (`Linux` reports egid in the set)
        assert_eq!(mget_groups(1000, &[1000, 4, 27]), vec![1000, 4, 27]);
        // adjacent duplicates go; the reduction compares the first element and the last one
        // kept, which is all GNU guarantees (`lib/mgetgroups.c:165-180`)
        assert_eq!(mget_groups(1000, &[4, 4, 27]), vec![1000, 4, 27]);
        // an empty supplementary list is just the id
        assert_eq!(mget_groups(0, &[]), vec![0]);
    }

    /// The whole line's order: real gid, effective gid when it differs, then the rest.
    #[test]
    fn sort_real_gid_first_is_the_printed_order() {
        assert_eq!(
            sort_real_gid_first(1000, 1000, &mget_groups(1000, &[4, 27])),
            vec![1000, 4, 27]
        );
        // a real and an effective gid that differ: both head the list, once each
        assert_eq!(
            sort_real_gid_first(100, 200, &mget_groups(200, &[4, 100, 200, 27])),
            vec![100, 200, 4, 27]
        );
        // the real gid is not in the effective one's list
        assert_eq!(
            sort_real_gid_first(100, 200, &mget_groups(200, &[4, 27])),
            vec![100, 200, 4, 27]
        );
        // `getgrouplist`'s list for a named user: its login group first, then the file
        // order, minus the gids already printed
        assert_eq!(
            sort_real_gid_first(100, 100, &[100, 27, 4]),
            vec![100, 27, 4]
        );
    }
}

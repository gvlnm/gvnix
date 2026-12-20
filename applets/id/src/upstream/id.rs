// Copyright © uutils contributors (MIT) — see `vendor/uutils-coreutils/LICENSE`.
//
// upstream: vendor/uutils-coreutils/src/uu/id/src/id.rs@dc1efd89948a9ca4c78c3a4b9a6ac891019a8c69
//           (`sort_real_gid_first`, and the job `group_list_real_gid_first` does)
//
// The two group-list orders GNU's `id` uses, kept as upstream names them. The order rules
// are GNU's, from the sources it builds them from, because upstream's are its own:
//
// * `mget_groups` is gnulib's `mgetgroups` (`vendor/…/lib/mgetgroups.c` is not vendored;
//   the rule is quoted from the unpacked 9.4 tree at `lib/mgetgroups.c:158-196`): the id
//   asked for first, then `getgroups()` with any element equal to the first or to the one
//   just kept dropped. uutils reaches the same place with `sort_groups`
//   (`src/uucore/src/lib/features/entries.rs:92-99`), which *rotates* the effective gid to
//   the front instead of prepending it — so a list that already holds it twice keeps the
//   second copy, which GNU's reduction drops.
// * `sort_real_gid_first` is upstream's, and it is `print_group_list`'s order
//   (`src/group-list.c:49-83`): real gid, effective gid when it differs, then the list
//   without those two. Upstream's body tests "not already in the result"; GNU filters
//   exactly `rgid` and `egid` out of the `mgetgroups` list, which differs only for a
//   supplementary list with a non-adjacent duplicate — one `setgroups(2)` does not give
//   (measured: `setpriv --groups=4,20,4 --reuid 1000 --regid 1000 id -G` prints
//   `1000 4 20`, and so does this).

/// The list GNU's default `groups=` and `id -G` build from `getgroups()`: `gid` first,
/// then the supplementary ids, skipping any equal to `gid` or to the one just added
/// (`lib/mgetgroups.c:158-162` for the prepending, `:181-194` for that reduction).
pub fn mget_groups(gid: u32, supplementary: &[u32]) -> Vec<u32> {
    let mut out = vec![gid];
    for &g in supplementary {
        if g != out[0] && Some(&g) != out.last() {
            out.push(g);
        }
    }
    out
}

/// The order of `id -G` (`src/group-list.c:49-83`): the real gid, then the effective one
/// when it differs, then `groups` — the `mgetgroups` list, or `getgrouplist`'s for a named
/// user — without the two already printed.
///
/// upstream's `sort_real_gid_first` takes the raw `getgroups()` list and skips what is
/// already in the result. Same answer for every list a kernel gives; kept as the
/// reference's two steps so the difference cannot be hidden by an accidental de-duplication.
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

    /// The reference's own examples: the list is the effective gid first, then
    /// `getgroups()` without repeats of either boundary.
    #[test]
    fn mget_groups_prepends_and_reduces() {
        assert_eq!(mget_groups(100, &[4, 27]), vec![100, 4, 27]);
        // a supplementary list that already starts with the effective gid: the second copy
        // is equal to the first element and goes (`Linux` reports egid in the set)
        assert_eq!(mget_groups(100, &[100, 4, 27]), vec![100, 4, 27]);
        // adjacent duplicates go; the reduction compares the first element and the last one
        // kept, which is all GNU guarantees (`lib/mgetgroups.c:165-180`)
        assert_eq!(mget_groups(100, &[4, 4, 27]), vec![100, 4, 27]);
        // an empty supplementary list is just the id
        assert_eq!(mget_groups(0, &[]), vec![0]);
    }

    /// `-G`'s order, and that `-r` does not change it (`id -G` is the real gid first in
    /// GNU either way — the upstream test `test_id_groups_ordering` pins that too).
    #[test]
    fn sort_real_gid_first_is_the_dash_groups_order() {
        assert_eq!(
            sort_real_gid_first(100, 100, &mget_groups(100, &[4, 27])),
            vec![100, 4, 27]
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

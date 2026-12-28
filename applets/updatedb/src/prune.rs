//! The prune lists (§2), matched the way plocate matches them
//! (`plocate-1.1.19/lib/lib.cpp:45-80`, `208-230`).
//!
//! A path list is matched by *exact* equality with a whole directory path, in the order
//! `dir_path_cmp` gives — the order the walk itself meets directories in, which is why a
//! single rising index is enough there. It is not a prefix test: `/work/t/Docs` prunes that
//! directory and nothing else, which is why the trailing slash `/work/t/Docs/` in a config
//! file matches nothing at all (§2's pitfall, measured).
//!
//! A name list is matched against a directory entry's name, and only stops a walk from
//! *going into* it — the entry itself is stored like any other (`updatedb.cpp:693-699`).

use gvnix_applet_api::prelude::*;

use crate::args::UpdatedbArgs;
use crate::conf::Config;

/// What the walk asks about a directory or an entry.
#[derive(Debug, Default)]
pub struct Pruner {
    names: Vec<Vec<u8>>,
    paths: Vec<Vec<u8>>,
    /// Already upper-cased, as `conf_prepare` leaves `conf_prunefs` (`conf.cpp:626-630`).
    fs: Vec<Vec<u8>>,
    bind_mounts: bool,
    /// `/proc/self/mountinfo`'s directories whose filesystem type is in `fs`.
    excluded: Vec<Vec<u8>>,
    /// The destinations of bind mounts, in `dir_path_cmp` order.
    bind: Vec<Vec<u8>>,
}

impl Pruner {
    /// Build the lists from what §2's options and the config file left, in plocate's shape:
    /// a replacing option dropped the config's list, an `-add-` one joined it
    /// (`conf.cpp:462-493`).
    pub fn new(
        a: &UpdatedbArgs,
        conf: &Config,
        bind_mounts: bool,
        mounts: Vec<MountEntry>,
    ) -> Pruner {
        let mut p = Pruner {
            names: merge(a.replaced_names, &conf.prune_names, &a.prune_names),
            paths: merge(a.replaced_paths, &conf.prune_paths, &a.prune_paths),
            fs: merge(a.replaced_fs, &conf.prune_fs, &a.prune_fs)
                .into_iter()
                .map(|s| s.to_ascii_uppercase())
                .collect(),
            bind_mounts,
            ..Pruner::default()
        };
        p.paths = dedup(p.paths, dir_path_cmp);
        p.names = dedup(p.names, |a, b| a.cmp(b));
        p.fs.sort();
        p.fs.dedup();
        p.excluded = mounts
            .iter()
            .filter(|m| p.fs.contains(&m.fstype.to_ascii_uppercase().into_bytes()))
            .map(|m| m.target.clone())
            .collect();
        if bind_mounts {
            p.bind = bind_mount_points(&mounts);
        }
        p
    }

    /// `conf_prunenames`: a directory entry's name, byte for byte, case included —
    /// `PRUNENAMES="DOCS"` does not prune `Docs` (§2's pitfall, measured).
    pub fn name(&self, name: &[u8]) -> bool {
        self.names.iter().any(|n| n == name)
    }

    /// `string_list_contains_dir_path(&conf_prunepaths, …, path)`.
    pub fn path(&self, path: &[u8]) -> bool {
        contains_dir_path(&self.paths, path)
    }

    /// `filesystem_is_excluded`: plocate compares the *directory's own path* with the
    /// mount points in `/proc/mounts` whose type is in the list (`updatedb.cpp:162-206`),
    /// and only ever asks when the directory is on a different device from its parent.
    pub fn filesystem(&self, path: &[u8]) -> bool {
        !self.excluded.is_empty() && self.excluded.iter().any(|t| t == path)
    }

    /// `--prune-bind-mounts` and `is_bind_mount` (`bind-mount.cpp:203-215`).
    pub fn bind_mount(&self, path: &[u8]) -> bool {
        self.bind_mounts && contains_dir_path(&self.bind, path)
    }
}

/// `string_list_contains_dir_path` (`lib.cpp:208-230`) without the rising index: the same
/// exact-equality answer over a list in `dir_path_cmp` order.
fn contains_dir_path(list: &[Vec<u8>], path: &[u8]) -> bool {
    list.iter().any(|e| crate::platform::same_path(e, path))
}

/// plocate's `dir_path_cmp` (`lib.cpp:43-65`), transcribed: the first byte where the paths
/// differ decides, a path that runs out first is the lesser, and a `/` at that byte — a
/// component terminator — is lesser than anything else there. So of `/a`, `/a/b`, `/a-b`
/// and `/a0` the order is `/a`, `/a/b`, `/a-b`, `/a0`: the terminator outranks no `-`, it
/// loses to it, which is what the reference's rising prune index walks with.
fn dir_path_cmp(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    let mut i = 0;
    while i < a.len() && i < b.len() && a[i] == b[i] {
        i += 1;
    }
    match (a.get(i), b.get(i)) {
        (None, None) => std::cmp::Ordering::Equal,
        (None, Some(_)) => std::cmp::Ordering::Less,
        (Some(_), None) => std::cmp::Ordering::Greater,
        (Some(x), Some(y)) => {
            if x == y {
                std::cmp::Ordering::Equal
            } else if *x == b'/' {
                std::cmp::Ordering::Less
            } else if *y == b'/' {
                std::cmp::Ordering::Greater
            } else {
                x.cmp(y)
            }
        }
    }
}

/// `string_list_dir_path_sort` (`lib.cpp:196-201`).
pub fn sort_paths(list: &mut Vec<String>) {
    list.sort_by(|a, b| dir_path_cmp(a.as_bytes(), b.as_bytes()));
    list.dedup();
}

fn dedup(mut v: Vec<Vec<u8>>, cmp: impl Fn(&[u8], &[u8]) -> std::cmp::Ordering) -> Vec<Vec<u8>> {
    v.sort_by(|a, b| cmp(a, b));
    v.dedup();
    v
}

/// plocate's `var_clear` with `var_add_values`: a replacing option dropped what the config
/// file had given, an `-add-` one joined it (`conf.cpp:441-493`).
fn merge(replaced: bool, conf: &[String], cmd: &[String]) -> Vec<Vec<u8>> {
    let mut out = if replaced { Vec::new() } else { conf.to_vec() };
    out.extend(cmd.iter().cloned());
    out.iter().map(|s| s.as_bytes().to_vec()).collect()
}

/// plocate's `rebuild_bind_mount_paths` (`bind-mount.cpp:161-201`): of the mounts that
/// share a device, a mount point whose root inside that device is *deeper* than another
/// mount's root — or equal to an older mount's — is a bind mount of something else, and is
/// pruned as a whole.
fn bind_mount_points(mounts: &[MountEntry]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = Vec::new();
    for me in mounts {
        for other in mounts.iter().filter(|o| o.dev == me.dev && o.id != me.id) {
            let deeper = me.root.len() > other.root.len() && me.root.starts_with(&other.root);
            let duplicate = me.root == other.root && me.id > other.id;
            if deeper || duplicate {
                out.push(me.target.clone());
                break;
            }
        }
    }
    out.sort_by(|a, b| dir_path_cmp(a, b));
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mount(id: u64, dev: (u64, u64), root: &str, target: &str, fstype: &str) -> MountEntry {
        MountEntry {
            id,
            parent: 0,
            dev,
            root: root.into(),
            target: target.into(),
            options: String::new(),
            fstype: fstype.into(),
            source: Vec::new(),
            super_options: String::new(),
        }
    }

    /// The command line's own lists, with the replacing flags as `-n`/`-e`/`-f` leave them
    /// off and `--prunenames`/`--prunepaths`/`--prunefs` set them.
    fn args(names: &[&str], paths: &[&str], fs: &[&str]) -> UpdatedbArgs {
        UpdatedbArgs {
            prune_names: names.iter().map(|s| s.to_string()).collect(),
            prune_paths: paths.iter().map(|s| s.to_string()).collect(),
            prune_fs: fs.iter().map(|s| s.to_string()).collect(),
            replaced_names: !names.is_empty(),
            replaced_paths: !paths.is_empty(),
            replaced_fs: !fs.is_empty(),
            ..UpdatedbArgs::default()
        }
    }

    #[test]
    fn a_path_prune_is_exact_and_cascades() {
        let pr = Pruner::new(
            &args(&[], &["/work/t/Docs"], &[]),
            &Config::default(),
            false,
            vec![],
        );
        assert!(pr.path(b"/work/t/Docs"));
        // Not a prefix test: the trailing slash matches nothing (measured, §2's pitfall).
        assert!(!pr.path(b"/work/t/Docs/"));
        assert!(!pr.path(b"/work/t/Docs/r.md"));
        assert!(!pr.path(b"/work/t"));
    }

    #[test]
    fn names_are_the_exact_spellings_of_directories_only() {
        let pr = Pruner::new(
            &args(&[".git", "node_modules"], &[], &[]),
            &Config::default(),
            false,
            vec![],
        );
        assert!(pr.name(b".git"));
        assert!(!pr.name(b".GIT"));
        assert!(!pr.name(b"x.git"));
    }

    #[test]
    fn filesystems_match_the_mount_table_by_type_case_insensitively() {
        let pr = Pruner::new(
            &args(&[], &[], &["tmpfs"]),
            &Config::default(),
            false,
            vec![mount(1, (0, 73), "/", "/dev/shm", "tmpfs")],
        );
        assert!(pr.filesystem(b"/dev/shm"));
        assert!(!pr.filesystem(b"/dev"));
        assert!(!pr.filesystem(b"/dev/shm/x"));
    }

    #[test]
    fn bind_mounts_are_the_deep_roots_of_a_shared_device() {
        let mounts = vec![
            mount(1, (8, 1), "/", "/data", "ext4"),
            mount(2, (8, 1), "/home", "/data/home", "ext4"),
            mount(3, (8, 1), "/home", "/older", "ext4"),
        ];
        let a = args(&[], &[], &[]);
        let on = Pruner::new(&a, &Config::default(), true, mounts.clone());
        assert!(on.bind_mount(b"/data/home"));
        assert!(on.bind_mount(b"/older")); // the duplicate of an older mount's root
        assert!(!on.bind_mount(b"/data"));
        // Off, the same lists are not consulted at all (§2).
        let off = Pruner::new(&a, &Config::default(), false, mounts);
        assert!(!off.bind_mount(b"/data/home"));
    }

    /// `-e` adds to what the config gave; `--prunepaths` would have replaced it (§2).
    #[test]
    fn the_config_and_the_command_line_join() {
        let conf = Config {
            prune_paths: vec!["/tmp".into()],
            ..Config::default()
        };
        // `-e` adds to what the file gave, so nothing here is marked as replaced.
        let mut a = UpdatedbArgs {
            prune_paths: vec!["/work/t/deep".into()],
            ..UpdatedbArgs::default()
        };
        a.replaced_paths = false;
        let pr = Pruner::new(&a, &conf, false, vec![]);
        assert!(pr.path(b"/tmp"));
        assert!(pr.path(b"/work/t/deep"));
    }

    #[test]
    fn dir_path_cmp_orders_components_not_bytes() {
        let mut v: Vec<Vec<u8>> = vec![
            b"/a0".to_vec(),
            b"/a/b".to_vec(),
            b"/a-b".to_vec(),
            b"/a".to_vec(),
        ];
        v.sort_by(|a, b| dir_path_cmp(a, b));
        assert_eq!(
            v,
            vec![
                b"/a".to_vec(),
                b"/a/b".to_vec(),
                b"/a-b".to_vec(),
                b"/a0".to_vec()
            ]
        );
    }

    #[test]
    fn sorting_paths_dedups_them() {
        let mut v = vec!["/b".to_string(), "/a".to_string(), "/b".to_string()];
        sort_paths(&mut v);
        assert_eq!(v, ["/a", "/b"]);
    }
}

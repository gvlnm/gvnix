//! `run`: the mount table, the operands, and one row per file system.
//!
//! This is a port of `df.c`'s `get_file_systems` half: `filter_mount_list`
//! (`df.c:717-844`), `get_dev` (`df.c:1013-1262`), `get_point` (`df.c:1373-1469`),
//! `get_device` (`df.c:1292-1368`), `get_field_values` (`df.c:941-976`) and
//! `add_to_grand_total` (`df.c:979-998`). It reads the system only through `RunCtx`:
//! `ctx.mounts()` for the table and `ctx.statfs()` for the usage — the two services the
//! test fakes reach (`GVNIX_TEST_MOUNTINFO`, `GVNIX_TEST_STATFS`; spec card §7 pitfall 3,
//! docs/04 §0 row 0.46). `ctx.fs()` is used only for what GNU `stat`s and resolves.

use crate::args::DfArgs;
use crate::schema::DF;
use crate::units;

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::{dev_major, dev_minor};

/// `struct fs_usage` (`lib/fsusage.h`), as `get_fs_usage` fills it (`lib/fsusage.c:118-160`).
#[derive(Clone, Copy, Debug)]
struct Usage {
    blocksize: u64,
    blocks: u64,
    bfree: u64,
    bavail: u64,
    /// `fsu_bavail_top_bit_set`: a `bavail` that is negative as an `intmax_t`.
    bavail_top: bool,
    files: u64,
    ffree: u64,
}

/// The placeholder usage of an inaccessible or shadowed entry: every value unknown
/// (`df.c:1057-1064`, `df.c:1078-1085`).
const UNKNOWN_USAGE: Usage = Usage {
    blocksize: u64::MAX,
    blocks: u64::MAX,
    bfree: u64::MAX,
    bavail: u64::MAX,
    bavail_top: false,
    files: u64::MAX,
    ffree: u64::MAX,
};

/// `struct field_values_t` for one of the two column families (`df.c:227-237`), filled by
/// `get_field_values` (`df.c:941-976`). `u64::MAX` is GNU's unknown.
#[derive(Clone, Copy, Debug)]
struct Fv {
    units: u64,
    total: u64,
    /// `available`: what non-privileged users have (`f_bavail`, `f_ffree`).
    available: u64,
    /// `available_to_root`: `f_bfree` / `f_ffree`.
    to_root: u64,
    used: u64,
    neg_available: bool,
    neg_used: bool,
}

fn field_values(u: &Usage) -> (Fv, Fv) {
    // Inodes: units 1, `used = files - ffree`, negative if that is (`df.c:944-955`).
    let iv = Fv {
        units: 1,
        total: u.files,
        available: u.ffree,
        to_root: u.ffree,
        used: u.files.wrapping_sub(u.ffree),
        neg_available: false,
        neg_used: u.files < u.ffree,
    };
    let mut bv = Fv {
        units: u.blocksize,
        total: u.blocks,
        available: u.bavail,
        to_root: u.bfree,
        used: u.blocks.wrapping_sub(u.bfree),
        neg_available: u.bavail_top && units::known(u.bavail),
        neg_used: false,
    };
    if units::known(bv.total) && units::known(bv.to_root) {
        bv.used = bv.total.wrapping_sub(bv.to_root);
        bv.neg_used = bv.total < bv.to_root;
    } else {
        bv.used = u64::MAX;
    }
    if !units::known(iv.total) || !units::known(iv.available) {
        // `known_value (total) && known_value (available_to_root)`: otherwise unknown.
        return (
            bv,
            Fv {
                used: u64::MAX,
                neg_used: false,
                ..iv
            },
        );
    }
    (bv, iv)
}

/// A row of the table, in the schema's terms: `None` is a value the file system does not
/// give, which the formatter prints as GNU's `-`.
#[derive(Clone, Debug, Default)]
pub struct RowData {
    pub source: Option<Vec<u8>>,
    pub fstype: Option<Vec<u8>>,
    pub target: Option<Vec<u8>>,
    pub file: Option<Vec<u8>>,
    pub size: Option<u64>,
    pub used: Option<u64>,
    pub avail: Option<u64>,
    pub use_pct: Option<u64>,
    pub itotal: Option<u64>,
    pub iused: Option<u64>,
    pub iavail: Option<u64>,
    pub iuse_pct: Option<u64>,
}

impl RowData {
    /// The bytes of one field family: `df_readable (neg, v, input_units, output_units)`
    /// without the human path. A value the schema's `U64` cannot carry — unknown, or
    /// negative (which GNU prints with a `-`: `df.c:883-895`, `add_uint_with_neg_flag`) —
    /// is `None`; NOTES.md, "A file system that reports a negative count".
    fn bytes(v: u64, units: u64, neg: bool) -> Option<u64> {
        if !units::known(v) || neg {
            return None;
        }
        Some((v as u128).wrapping_mul(units as u128) as u64)
    }

    /// `df.c:1186-1215` for one family: the percentage, or `-`.
    fn pct(v: &Fv) -> Option<u64> {
        if v.neg_used || v.neg_available {
            // GNU falls back on floating point here (`df.c:1206-1215`); a value that is
            // negative in one of the two columns is not one `df` can total meaningfully.
            return None;
        }
        units::percentage(v.used, v.available)
    }

    fn from_usage(
        u: &Usage,
        source: &[u8],
        fstype: &[u8],
        target: &[u8],
        file: Option<&[u8]>,
    ) -> RowData {
        let (bv, iv) = field_values(u);
        RowData {
            source: Some(source.to_vec()),
            fstype: Some(fstype.to_vec()),
            target: Some(target.to_vec()),
            file: file.map(|f| f.to_vec()),
            size: Self::bytes(bv.total, bv.units, false),
            used: Self::bytes(bv.used, bv.units, bv.neg_used),
            avail: Self::bytes(bv.available, bv.units, bv.neg_available),
            use_pct: Self::pct(&bv),
            itotal: Self::bytes(iv.total, 1, false),
            iused: Self::bytes(iv.used, 1, iv.neg_used),
            iavail: Self::bytes(iv.available, 1, false),
            iuse_pct: Self::pct(&iv),
        }
    }
}

/// `ME_DUMMY_0` and the `"none"` case (`lib/mountlist.c:171-200`), as the
/// `/proc/self/mountinfo` reader uses it with `Bind` false (`mountlist.c:583-589`).
///
/// `devtmpfs` and `squashfs` are added: every golden and every `gnu-diff` row here is
/// produced by the reference image's `df`, which is Ubuntu's `coreutils 9.4-3ubuntu6.3`
/// (`tests/gnu-ref/Dockerfile:10`, `tests/gnu-ref/VERSIONS.md`) and carries Debian's
/// `treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch`. In the image:
///
/// ```console
/// $ zcat /usr/share/doc/coreutils/changelog.Debian.gz | grep -A6 devtmpfs
///   - d/p/treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch:
///     + Avoid displaying snaps in output from df and other tools, by
///       excluding display of squashfs filesystems.
///       (LP #1219529, #1756595)
///     + Exclude devtmpfs filesystems in output from df and other tools
///       since it is a dummy filesystem.
///       (LP #1219529)
/// ```
///
/// that is: the patch extends the `ME_DUMMY_0` list above with those two types, so plain
/// `df` hides them (`df.c:1022`/`df.c:743`: `me_dummy && !show_all_fs && !show_listed_fs`),
/// `-a` shows them (`show_all_fs = true`, `df.c:1623-1625`), and an operand on one of them is still
/// printed (`show_listed_fs`: "even if it's a dummy (automounter) entry", `df.c:70`).
/// Pristine 9.4 prints them: this is a deviation from upstream, not a bug in our copy —
/// NOTES.md, "The reference build's dummy file systems", and UPSTREAM.md, "The reference
/// build is patched", record it; measured with
/// `cargo xtask gnu-run df -- -t devtmpfs` (`no file systems processed`, `df.c:1849`).
pub fn is_dummy(fstype: &str) -> bool {
    matches!(
        fstype,
        "autofs"
            | "proc"
            | "subfs"
            | "debugfs"
            | "devpts"
            | "fusectl"
            | "fuse.portal"
            | "mqueue"
            | "rpc_pipefs"
            | "sysfs"
            | "devfs"
            | "kernfs"
            | "ignore"
            | "none"
            // Ubuntu's patch, not upstream's list: see the note above.
            | "devtmpfs"
            | "squashfs"
    )
}

/// `ME_REMOTE` (`lib/mountlist.c:238-254`).
pub fn is_remote(devname: &[u8], fstype: &str) -> bool {
    if let Some(r) = crate::platform::remote(devname) {
        return r;
    }
    devname.contains(&b':')
        || (devname.starts_with(b"//") && matches!(fstype, "smbfs" | "smb3" | "cifs"))
        || matches!(
            fstype,
            "acfs" | "afs" | "coda" | "auristorfs" | "fhgfs" | "gpfs" | "ibrix" | "ocfs2" | "vxfs"
        )
        || devname == b"-hosts"
}

/// `selected_fstype` / `excluded_fstype` (`df.c:649-677`); a `None` type (the total row)
/// is always selected and never excluded.
fn type_selected(fstype: Option<&[u8]>, list: &[Vec<u8>]) -> bool {
    match (list.is_empty(), fstype) {
        (true, _) | (_, None) => true,
        _ => list.iter().any(|t| Some(t.as_slice()) == fstype),
    }
}

fn type_excluded(fstype: Option<&[u8]>, list: &[Vec<u8>]) -> bool {
    match (list.is_empty(), fstype) {
        (true, _) | (_, None) => false,
        _ => list.iter().any(|t| Some(t.as_slice()) == fstype),
    }
}

/// `(major, minor)` of an `st_dev`, as `makedev` does the reverse (`stat.h`).
fn split(st_dev: u64) -> (u64, u64) {
    (
        dev_major(st_dev).unwrap_or(0),
        dev_minor(st_dev).unwrap_or(0),
    )
}

/// Bytes of a mount table field back to a path (`ls` does the same; the byte→`OsString`
/// conversion is the only platform-dependent thing `df` needs, since the mount table and the
/// usage counters come from the core's `mounts`/`statfs`).
fn path_of(b: &[u8]) -> PathBuf {
    PathBuf::from(crate::platform::os_from_bytes(b.to_vec()))
}

/// What the duplicate check decided for one entry (`df.c:762-791`).
enum Take {
    /// Neither entry is discarded: this one joins the list.
    Both,
    /// The entry already listed for the device is replaced by this one.
    Replace,
    /// This entry is the one dropped.
    Drop,
}

/// The state of one `df` run: the arguments, the system services, and the table being built.
struct Sess<'a> {
    a: &'a DfArgs,
    ctx: &'a RunCtx,
    io: &'a mut StageIo,
    mounts: Vec<MountEntry>,
    /// `show_listed_fs` (`df.c:69-71`): true when operands were given, which makes the
    /// file system of a listed entry count even if it is a dummy or empty one.
    show_listed: bool,
    /// `file_systems_processed` (`df.c:79-80`).
    processed: bool,
    /// `grand_fsu` (`df.c:127`): the `--total` accumulator, in bytes and inodes.
    total: Usage,
    /// `devlist_table` (`df.c:60`, `df.c:693-715`): for a device number, the last kept
    /// entry that named it. Only built with `-a`, because `filter_mount_list` frees it
    /// otherwise (`df.c:833-834`) — which is why the `me_for_dev` check of `get_dev`
    /// (`df.c:1066-1080`) only ever fires with `-a`.
    devlist: Vec<((u64, u64), usize)>,
    /// `me->me_dev = (dev_t) -2` (`df.c:1443,1452`): an entry whose mount point is not
    /// what the table said; never matches a device again.
    bad_dev: Vec<usize>,
    /// Whether the table is one of the core's test fakes (`GVNIX_TEST_MOUNTINFO`, spec card
    /// §7 pitfall 3). A real table is cross-checked against the system by `stat`, as
    /// `df.c:744` and `df.c:1448` do, because that is how `df` notices a mount point that
    /// something else is now mounted over. The points of a faked table are not places on
    /// this system, so its own device numbers decide (NOTES.md).
    faked_table: bool,
}

impl<'a> Sess<'a> {
    /// `filter_mount_list` (`df.c:717-844`): drop the duplicate entries of a device,
    /// keeping the entry that describes the device best. With `-a` (`devices_only`) the
    /// list is not filtered at all; only the device table is built.
    fn filter_mount_list(&mut self, devices_only: bool) -> Vec<usize> {
        let mut kept: Vec<usize> = Vec::new();
        for i in 0..self.mounts.len() {
            // Owned copies: the loop asks the system for a device number (`dev_of`), which
            // needs `&mut self`.
            let me = self.mounts[i].clone();
            let (dummy, remote) = (is_dummy(&me.fstype), is_remote(&me.source, &me.fstype));
            let mut dev = me.dev;
            let filtered_out = (remote && self.a.show_local)
                || (dummy && !self.a.show_all && !self.show_listed)
                || !type_selected(Some(me.fstype.as_bytes()), &self.a.types)
                || type_excluded(Some(me.fstype.as_bytes()), &self.a.exclude_types);
            if !filtered_out {
                // `df.c:744`: `stat (me->me_mountdir, &buf)`. When the point is gone or
                // cannot be read, the table's own device number stands, as `buf.st_dev =
                // me->me_dev` does there.
                dev = self.stat_dev(i).unwrap_or(me.dev);
            }
            // An entry that is not listed at all (`-t`, `-x`, `-l`, a dummy) never takes
            // part in the duplicate check; it is kept, and `get_dev` drops it later
            // (`df.c:742-751`).
            let pos = if filtered_out {
                None
            } else {
                self.devlist.iter().position(|(d, _)| *d == dev)
            };
            let p0 = pos.unwrap_or(usize::MAX);
            let take = if let Some(p) = pos {
                let seen = self.mounts[kept[p]].clone();
                let target_nearer_root = seen.target.len() > me.target.len();
                // `df.c:758-761`: with a bind mount, prefer the entry that exposes more of
                // the source, that is, the one whose own root within it is deeper.
                let source_below_root = seen.root.len() < me.root.len();
                let both_remote = remote && is_remote(&seen.source, &seen.fstype);
                if !self.a.total && both_remote && seen.source != me.source {
                    // `df.c:762-768`: remote entries with different locations are all kept
                    // — unless a grand total is being built.
                    Take::Both
                } else {
                    // `df.c:769-781`: let a real device name, a point nearer the root of
                    // the device, or an entry over-mounted on a new device win.
                    let replace = (me.source.contains(&b'/') && !seen.source.contains(&b'/'))
                        || (target_nearer_root && !source_below_root)
                        || (seen.source != me.source && me.target == seen.target);
                    if replace { Take::Replace } else { Take::Drop }
                }
            } else {
                Take::Both
            };
            match take {
                // The new entry takes the place the discarded one had in the list, and is
                // not added a second time (`df.c:782-785`).
                Take::Replace if !devices_only => {
                    kept[p0] = i;
                    continue;
                }
                // The entry being processed is the one dropped (`df.c:787-791`). With `-a`
                // the mount list is never rebuilt, so every entry is still printed
                // (`df.c:798-800`); only the device table would have dropped it.
                Take::Drop if !devices_only => {
                    continue;
                }
                _ => {}
            }
            kept.push(i);
            if let Some(p) = self.devlist.iter().position(|(d, _)| *d == dev) {
                // `hash_entry->seen_last = devlist` (`df.c:812-815`): lookups answer with
                // the latest entry seen for the device.
                self.devlist[p].1 = kept.len() - 1;
            } else {
                self.devlist.push((dev, kept.len() - 1));
            }
        }
        kept
    }

    /// The device number of entry `i` as the system answers it now (`stat
    /// (me->me_mountdir, &buf)`, `df.c:744`, `df.c:1448`). `None`: the mount point cannot
    /// be stated, which is what makes `df` fall back to the table's own number
    /// (`buf.st_dev = me->me_dev`) or mark the entry bogus (`me_dev = (dev_t) -2`).
    fn stat_dev(&mut self, i: usize) -> Option<(u64, u64)> {
        if self.faked_table {
            return None;
        }
        // macOS (api-0.147): when the system names the mount point (statfs's `mount_point`,
        // `None` on Linux) and it is this entry's own, the table's device (the volume's id)
        // stands: `/` is firmlinked to the Data volume and stats as it, which made the two one
        // device and hid the Data volume (measured on a Mac).
        let target = path_of(&self.mounts[i].target);
        if self
            .ctx
            .statfs(&target)
            .ok()
            .and_then(|s| s.mount_point)
            .as_deref()
            == Some(self.mounts[i].target.as_slice())
        {
            return Some(self.mounts[i].dev);
        }
        self.target_meta(i)?.dev.map(split)
    }

    /// The mount point of entry `i`, as the system answers it now.
    fn target_meta(&self, i: usize) -> Option<FileMeta> {
        if self.bad_dev.contains(&i) {
            return None;
        }
        self.ctx
            .fs()
            .metadata(&path_of(&self.mounts[i].target), true)
            .ok()
    }

    /// `devlist_for_dev` (`df.c:693-715`).
    fn me_for_dev(&self, dev: (u64, u64)) -> Option<usize> {
        self.devlist
            .iter()
            .rev()
            .find(|(d, _)| *d == dev)
            .map(|(_, i)| *i)
    }

    /// `get_fs_usage` (`lib/fsusage.c:96-160`): `statvfs` of the point, in the core's
    /// authorized form so the test fakes answer (`RunCtx::statfs`).
    fn usage(&self, point: &Path, device: Option<&[u8]>) -> Result<Usage, std::io::Error> {
        let s = self.ctx.statfs(point)?;
        let _ = device; // GNU passes it only to the HP-NetInfo/NFS probes
        Ok(Usage {
            blocksize: s.block_size,
            blocks: s.blocks,
            bfree: s.blocks_free,
            bavail: s.blocks_avail,
            bavail_top: (s.blocks_avail as i64) < 0,
            files: s.files,
            ffree: s.files_free,
        })
    }

    /// `get_dev` (`df.c:1013-1262`): one row for the file system `device` mounted at
    /// `mount_point`, asked for by `file`, measured at `stat_file`.
    #[allow(clippy::too_many_arguments)]
    fn get_dev(
        &mut self,
        device: Option<&[u8]>,
        mount_point: Option<&[u8]>,
        file: Option<&[u8]>,
        stat_file: Option<&[u8]>,
        fstype: Option<&str>,
        me_dummy: bool,
        me_remote: bool,
        force: Option<&Usage>,
        process_all: bool,
    ) {
        // `df.c:1019-1029`: the same omissions as the table filter, per row.
        if me_remote && self.a.show_local {
            return;
        }
        if me_dummy && !self.a.show_all && !self.show_listed {
            return;
        }
        let ftype = fstype.map(str::as_bytes);
        if !type_selected(ftype, &self.a.types) || type_excluded(ftype, &self.a.exclude_types) {
            return;
        }
        // `df.c:1028-1031`: a relative mount point (what a network namespace's
        // `/proc/mounts` holds) names no place to measure, so the whole entry is
        // skipped — unless an operand forced the counters from a path we stat'd.
        if force.is_none() && mount_point.is_some_and(|p| !crate::platform::is_rooted(p)) {
            return;
        }
        let point = mount_point;
        let mut unknown_type = false;
        let mut usage = match force {
            Some(u) => *u,
            None => {
                // `df.c:1038-1040`: `stat_file` else the mount point else the device.
                let at = match stat_file.or(point).or(device) {
                    Some(p) => path_of(p),
                    None => return,
                };
                match self.usage(&at, device) {
                    Ok(u) => u,
                    Err(e) => {
                        // `df.c:1046-1064`: a system entry that is gone or unreadable
                        // becomes a placeholder row when listing everything with `-a`;
                        // without `-a` it is dropped, and with operands it is an error.
                        if process_all
                            && (e.kind() == std::io::ErrorKind::PermissionDenied
                                || e.kind() == std::io::ErrorKind::NotFound)
                        {
                            if !self.a.show_all {
                                return;
                            }
                            // `df.c:1052`: the type of a file system that cannot be
                            // measured is reported as unknown too.
                            unknown_type = true;
                            UNKNOWN_USAGE
                        } else {
                            self.io.soft_error(&at, &e);
                            return;
                        }
                    }
                }
            }
        };
        let mut kind: Vec<u8> = fstype.map(str::as_bytes).unwrap_or_default().to_vec();
        if unknown_type {
            kind = b"-".to_vec();
        }
        if process_all && self.a.show_all && !self.faked_table {
            // `df.c:1066-1080`: with `-a`, a mount point whose device is no longer the
            // one the table named is reported with placeholders — those statistics are
            // not this device's.
            let dev = self
                .ctx
                .fs()
                .metadata(&path_of(point.unwrap_or(b"")), true)
                .ok()
                .and_then(|m| m.dev.map(split));
            if let (Some(dev), Some(_)) = (dev, fstype)
                && let Some(i) = self.me_for_dev(dev)
            {
                let other = &self.mounts[i];
                if other.source != device.unwrap_or_default()
                    && !(is_remote(&other.source, &other.fstype) && me_remote)
                {
                    kind = b"-".to_vec();
                    usage = UNKNOWN_USAGE;
                }
            }
        }
        // `df.c:1088`: an empty file system is not shown unless asked for.
        if usage.blocks == 0 && !self.a.show_all && !self.show_listed {
            return;
        }
        if force.is_none() {
            self.processed = true;
        }

        let (bv, iv) = field_values(&usage);
        if self.a.total && force.is_none() {
            // `add_to_grand_total` (`df.c:979-998`): the sums are bytes and inodes.
            if units::known(iv.total) {
                self.total.files = self.total.files.wrapping_add(iv.total);
            }
            if units::known(iv.available) {
                self.total.ffree = self.total.ffree.wrapping_add(iv.available);
            }
            for (dst, src) in [
                (&mut self.total.blocks, bv.total),
                (&mut self.total.bfree, bv.to_root),
                (&mut self.total.bavail, bv.available),
            ] {
                if units::known(src) {
                    *dst = dst.wrapping_add((src as u128).wrapping_mul(bv.units as u128) as u64);
                }
            }
            self.total.bavail_top |= bv.neg_available;
        }

        let source = match device {
            None => b"-".to_vec(), // `df.c:1104`: an unknown device is `-`
            Some(d) => {
                // `df.c:1110-1131` (`has_uuid_suffix`): a device named through a long
                // symlink ending in a UUID is shown by the short name it points at.
                let mut d = d.to_vec();
                if process_all
                    && has_uuid_suffix(&d)
                    && let Ok(r) = self
                        .ctx
                        .fs()
                        .canonicalize(&path_of(&d), CanonMode::Existing)
                {
                    let rb = r.as_os_str().as_encoded_bytes();
                    if rb.first() == Some(&b'/') {
                        d = rb.to_vec();
                    }
                }
                d
            }
        };
        let fstype = if kind.is_empty() { b"-".to_vec() } else { kind };
        let mut row = RowData::from_usage(&usage, &source, &fstype, point.unwrap_or(b"-"), file);
        if force.is_some() {
            // The `--total` row, as `df.c:1246-1252` builds it: the device is `total`, the
            // mount point is `-` when the source column shows and `total` when it does
            // not, the type and the file are unknown.
            row.source = Some(b"total".to_vec());
            row.fstype = Some(b"-".to_vec());
            row.target = Some(if self.a.columns.contains(&crate::args::Column::Source) {
                b"-".to_vec()
            } else {
                b"total".to_vec()
            });
            row.file = None;
        }
        self.emit(&row);
    }

    /// Writes one row, setting only the fields `describe` made present (04 §2.2).
    fn emit(&mut self, row: &RowData) {
        let out = self.io.out();
        let present: Vec<FieldId> = (0..out.schema().fields.len() as FieldId)
            .filter(|i| out.schema().is_present(*i))
            .collect();
        let mut b = out.row();
        for id in present {
            let name = &*DF.fields[id as usize].path;
            let v = match name {
                "source" => bs_value(&row.source),
                "fstype" => bs_value(&row.fstype),
                "target" => bs_value(&row.target),
                "file" => bs_value(&row.file),
                "size" => opt_value(row.size),
                "used" => opt_value(row.used),
                "avail" => opt_value(row.avail),
                "use_pct" => opt_value(row.use_pct),
                "itotal" => opt_value(row.itotal),
                "iused" => opt_value(row.iused),
                "iavail" => opt_value(row.iavail),
                "iuse_pct" => opt_value(row.iuse_pct),
                _ => Value::Null,
            };
            b = b.set(id, v);
        }
        b.emit();
    }
}

fn bs_value(v: &Option<Vec<u8>>) -> Value {
    match v {
        Some(b) => Value::from(path_of(b).as_os_str()),
        None => Value::Null,
    }
}

fn opt_value(v: Option<u64>) -> Value {
    v.map_or(Value::Null, Value::from)
}

/// `has_uuid_suffix` (`df.c:930-938`).
fn has_uuid_suffix(s: &[u8]) -> bool {
    s.len() > 36
        && s[s.len() - 36..]
            .iter()
            .all(|c| matches!(c, b'-' | b'0'..=b'9' | b'a'..=b'f' | b'A'..=b'F'))
}

impl Sess<'_> {
    /// `get_all_entries` (`df.c:1475-1489`): one row per entry of the mount table.
    fn get_all_entries(&mut self) {
        // `filter_mount_list (show_all_fs)`: with `-a` nothing is dropped from the list,
        // but the device table is still built for `get_dev`'s over-mounted check.
        let kept = self.filter_mount_list(self.a.show_all);
        for i in kept {
            let me = self.mounts[i].clone();
            self.get_dev(
                Some(&me.source),
                Some(&me.target),
                None,
                None,
                Some(&me.fstype),
                is_dummy(&me.fstype),
                is_remote(&me.source, &me.fstype),
                None,
                true,
            );
        }
    }

    /// `get_entry` (`df.c:1472-1482`): the file system an operand is on.
    fn get_entry(&mut self, name: &[u8], meta: &FileMeta) {
        // `df.c:1475-1476`: a block or character device is looked up by name first: `df
        // /dev/sda1` reports the file system on that device, not the one holding the node.
        let is_dev = matches!(meta.kind, FileKind::Block | FileKind::Char);
        if is_dev && self.get_device(name) {
            return;
        }
        self.get_point(name, meta);
    }

    /// `get_device` (`df.c:1292-1368`): an operand that names a mounted device.
    fn get_device(&mut self, device: &[u8]) -> bool {
        // `canonicalize_file_name` of the operand; a name that does not exist stays as it is.
        let resolved = self
            .ctx
            .fs()
            .canonicalize(&path_of(device), CanonMode::Existing)
            .unwrap_or_else(|_| path_of(device));
        let want = resolved.as_os_str().as_encoded_bytes().to_vec();
        let mut best: Option<usize> = None;
        let mut best_len = usize::MAX;
        let mut best_accessible = false;
        let mut eclipsed = false;
        for i in 0..self.mounts.len() {
            let me = self.mounts[i].clone();
            // `df.c:1305-1309`: the device names are compared as the paths they resolve to.
            let canon = self
                .ctx
                .fs()
                .canonicalize(&path_of(&me.source), CanonMode::Existing)
                .ok()
                .map(|r| r.as_os_str().as_encoded_bytes().to_vec())
                .filter(|r| r.first() == Some(&b'/'))
                .unwrap_or_else(|| me.source.clone());
            if canon != want {
                continue;
            }
            // `last_device_for_mount` (`df.c:1265-1289`): a later entry on the same mount
            // point means this device is hidden behind another.
            let last = self.last_device_for_mount(&me.target);
            eclipsed = last.is_some() && last.as_deref() != Some(canon.as_slice());
            let len = me.target.len();
            if !eclipsed && (!best_accessible || len < best_len) {
                // `df.c:1317-1322`: prefer a candidate whose mount point can be stated.
                let this_accessible = self.target_meta(i).is_some();
                best_accessible |= this_accessible;
                if this_accessible || (!best_accessible && len < best_len) {
                    best = Some(i);
                    if len == 1 {
                        break; // `df.c:1331-1336`: the traditional root wins at once
                    }
                    best_len = len;
                }
            }
        }
        match best {
            Some(i) => {
                let me = self.mounts[i].clone();
                self.get_dev(
                    Some(&me.source),
                    Some(&me.target),
                    Some(device),
                    None,
                    Some(&me.fstype),
                    is_dummy(&me.fstype),
                    is_remote(&me.source, &me.fstype),
                    None,
                    false,
                );
                true
            }
            None if eclipsed => {
                // `df.c:1353-1358`
                self.io.err_record(
                    ErrRecord::new(
                        "df",
                        format!(
                            "cannot access {}: over-mounted by another device",
                            quote_name(path_of(device).as_os_str(), QuoteStyle::ShellEscapeAlways)
                        ),
                    )
                    .path(&path_of(device)),
                );
                true
            }
            None => false,
        }
    }

    /// `last_device_for_mount` (`df.c:1265-1289`): the device the table last named for a
    /// mount point, resolved where that is possible.
    fn last_device_for_mount(&self, mount: &[u8]) -> Option<Vec<u8>> {
        let last = self
            .mounts
            .iter()
            .filter(|m| m.target == mount)
            .next_back()?
            .source
            .clone();
        let canon = self
            .ctx
            .fs()
            .canonicalize(&path_of(&last), CanonMode::Existing)
            .ok()
            .map(|r| r.as_os_str().as_encoded_bytes().to_vec())
            .filter(|r| r.first() == Some(&b'/'));
        Some(canon.unwrap_or(last))
    }

    /// `get_point` (`df.c:1373-1469`): the file system holding an operand.
    fn get_point(&mut self, point: &[u8], meta: &FileMeta) {
        let want = meta.dev.map(split);
        // macOS (api-0.147): the file system's own mount point, from statfs. `/` is firmlinked to
        // the Data volume there, so the name and device steps below would pick `/` for a home
        // folder (macOS's df says /System/Volumes/Data). `None` on Linux: GNU's steps decide.
        if !self.faked_table
            && let Some(mp) = self
                .ctx
                .statfs(&path_of(point))
                .ok()
                .and_then(|s| s.mount_point)
            && let Some(me) = self.mounts.iter().find(|m| m.target == mp).cloned()
        {
            self.get_dev(
                Some(&me.source),
                Some(&me.target),
                Some(point),
                Some(point),
                Some(&me.fstype),
                is_dummy(&me.fstype),
                is_remote(&me.source, &me.fstype),
                None,
                false,
            );
            return;
        }
        // `df.c:1380-1383`: use the resolved path, so an unavailable mount point is never
        // statted.
        let resolved = self
            .ctx
            .fs()
            .canonicalize(&path_of(point), CanonMode::Existing)
            .ok()
            .map(|r| r.as_os_str().as_encoded_bytes().to_vec())
            .filter(|r| r.first() == Some(&b'/'));
        let mut best: Option<usize> = None;
        if let Some(res) = &resolved {
            let mut best_len = 0usize;
            for i in 0..self.mounts.len() {
                let me = &self.mounts[i];
                if me.fstype == "lofs" {
                    continue; // `df.c:1387`
                }
                if let Some(b) = best
                    && is_dummy(&self.mounts[b].fstype)
                    && is_dummy(&me.fstype)
                {
                    continue; // `df.c:1388`: a real entry always beats a dummy one
                }
                let t = &me.target;
                let len = t.len();
                if len < best_len
                    || len > res.len()
                    || (len > 1 && len != res.len() && res.get(len) != Some(&b'/'))
                    || res[..len] != t[..]
                {
                    continue;
                }
                best = Some(i);
                best_len = len;
            }
        }
        // `df.c:1405-1408`: the entry found by name must be the device the operand is on.
        if let (false, Some(i)) = (self.faked_table, best) {
            let target = self.mounts[i].target.clone();
            match self.ctx.fs().metadata(&path_of(&target), true) {
                Ok(m) if m.dev.map(split) == want => {}
                _ => best = None,
            }
        }
        // `df.c:1410-1439`: otherwise look for the device itself.
        if best.is_none()
            && let Some(want) = want
        {
            for i in 0..self.mounts.len() {
                let me = self.mounts[i].clone();
                // `df.c:1445`: the number the table gave is what is compared.
                let dev = me.dev;
                if self.bad_dev.contains(&i) || dev != want || me.fstype == "lofs" {
                    continue;
                }
                if let Some(b) = best
                    && is_dummy(&self.mounts[b].fstype)
                    && is_dummy(&me.fstype)
                {
                    continue;
                }
                // `df.c:1448-1453`: skip a table entry whose mount point is not on it.
                if self.stat_dev(i) != Some(dev) {
                    if !self.bad_dev.contains(&i) {
                        self.bad_dev.push(i);
                    }
                    continue;
                }
                best = Some(i);
            }
        }
        match best {
            Some(i) => {
                let me = self.mounts[i].clone();
                self.get_dev(
                    Some(&me.source),
                    Some(&me.target),
                    Some(point),
                    Some(point),
                    Some(&me.fstype),
                    is_dummy(&me.fstype),
                    is_remote(&me.source, &me.fstype),
                    None,
                    false,
                );
            }
            // `df.c:1460-1467`: no entry claims this file. `mount_for_path` is the
            // core's own "which entry covers this path" (docs/04 §0 row 0.46) and is what
            // answers where the mount points of the table cannot be stated — the faked
            // case, where device numbers never match (NOTES.md).
            None => {
                let abs = gvnix_applet_api::mount_for_path(
                    &self.mounts,
                    &self.ctx.cwd().join(path_of(point)),
                );
                if let Some(me) = abs {
                    let me = me.clone();
                    self.get_dev(
                        Some(&me.source),
                        Some(&me.target),
                        Some(point),
                        Some(point),
                        Some(&me.fstype),
                        is_dummy(&me.fstype),
                        is_remote(&me.source, &me.fstype),
                        None,
                        false,
                    );
                }
            }
        }
    }
}

/// `main` (`df.c:1571-1852`), in its order: the option checks that are not usage errors,
/// the operand `stat`s, the mount table, the rows, the total, and the final status.
pub fn run(a: &DfArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `df.c:1751-1770`: `-t x -x x` is reported for every such type and then `df` exits 1
    // without reading anything. Not a usage error: no "Try … --help" line.
    if !a.refuse.is_empty() {
        for m in &a.refuse {
            io.err_record(ErrRecord::new("df", m.clone()));
        }
        io.set_failed(1);
        return Ok(io.status());
    }

    // `df.c:1772-1788`: `stat` each operand first, "to make sure any corresponding
    // partition is automounted"; a failure is reported and that operand is dropped.
    let mut operands: Vec<(Vec<u8>, FileMeta)> = Vec::new();
    for o in &a.operands {
        match ctx.fs().metadata(Path::new(o), true) {
            Ok(m) => operands.push((o.as_encoded_bytes().to_vec(), m)),
            Err(e) => {
                io.soft_error(Path::new(o), &e);
            }
        }
    }

    // `df.c:1790-1808`: read the table. Failing to is fatal unless operands were given and
    // none of `-a`, `-l`, `-t`, `-x` was used; then it is only a warning.
    let mounts = match ctx.mounts() {
        Ok(m) => m,
        Err(e) => {
            let fatal = operands.is_empty()
                || a.show_all
                || a.show_local
                || !a.types.is_empty()
                || !a.exclude_types.is_empty();
            let msg = if fatal {
                "cannot read table of mounted file systems".to_string()
            } else {
                // `df.c:1805`: the warning form, and the run goes on with no table.
                "Warning: cannot read table of mounted file systems".to_string()
            };
            io.err_record(ErrRecord::new("df", msg).io(&e));
            if fatal {
                return Ok(Status::code(1));
            }
            Vec::new()
        }
    };

    let mut s = Sess {
        a,
        ctx,
        io,
        mounts,
        show_listed: !a.operands.is_empty(),
        processed: false,
        // `grand_fsu.fsu_blocksize = 1` (`df.c:1576`): the total is summed in bytes.
        total: Usage {
            blocksize: 1,
            blocks: 0,
            bfree: 0,
            bavail: 0,
            bavail_top: false,
            files: 0,
            ffree: 0,
        },
        devlist: Vec::new(),
        bad_dev: Vec::new(),
        faked_table: ctx.env("GVNIX_TEST_MOUNTINFO").is_some(),
    };

    // `df.c:1830-1839`: with operands, only their file systems are listed — even when
    // every one of them failed above, where GNU lists nothing.
    if a.operands.is_empty() {
        s.get_all_entries();
    } else {
        for (name, meta) in &operands {
            s.get_entry(name, meta);
        }
    }

    // `df.c:1841-1852`.
    if s.processed {
        if a.total {
            let u = s.total;
            s.get_dev(
                Some(b"total"),
                Some(b"-"),
                None,
                None,
                None,
                false,
                false,
                Some(&u),
                false,
            );
        }
    } else if s.io.status().is_ok() {
        // `df.c:1850`: the diagnostic only comes when nothing else has failed.
        s.io.err_record(ErrRecord::new("df", "no file systems processed"));
        return Ok(Status::code(1));
    }
    Ok(s.io.status())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use gvnix_applet_api::testing::{RunOutput, run_env};

    use super::is_dummy;
    use crate::Df;

    const FIX: [(&str, &str); 2] = [
        ("GVNIX_TEST_MOUNTINFO", "tests/fixtures/df/mountinfo"),
        ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
    ];

    fn df(argv: &[&str]) -> RunOutput {
        run_env::<Df>(argv, &[], &FIX)
    }

    fn out(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stdout).into_owned()
    }

    fn err(o: &RunOutput) -> String {
        String::from_utf8_lossy(&o.stderr).into_owned()
    }

    /// The table without its header line, as one string: what every case below compares.
    fn rows(o: &RunOutput) -> String {
        out(o).lines().skip(1).collect::<Vec<_>>().join("\n")
    }

    /// The same table split into fields: for the cases whose column widths are not the
    /// point, so the assertion says what the row *means*.
    fn fields(o: &RunOutput) -> Vec<Vec<String>> {
        rows(o)
            .lines()
            .map(|l| l.split_whitespace().map(str::to_string).collect())
            .collect()
    }

    #[test]
    fn the_table_of_the_fixture() {
        let o = df(&[]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            rows(&o),
            [
                "/dev/sda1        4000000 2800000    800000  78% /",
                "tmpfs              65536       0     65536   0% /dev",
                "server:/export   1024000  768000    128000  86% /mnt/nfs",
                "/dev/sdc9           8000    4000      3600  53% /opt",
                "/dev/sde1           4000    1952      1952  50% /media/My Disk",
                "/dev/sdd1          16000   15600       400  98% /mnt/srv",
                "server:/one         4000    2400      1200  67% /mnt/a",
                "server:/two         4000    2400      1200  67% /mnt/b",
            ]
            .join("\n"),
            "the pseudo mounts, the duplicate device of /home and the two entries of /opt \
             are what `filter_mount_list` (df.c:1370-1420) decides about"
        );
        // `devtmpfs` and `squashfs` (the fixture's rows 18 and 19) are not here: the
        // reference build's patch makes them dummy (`is_dummy`), and `df.c:743`/
        // `df.c:1022` drop a dummy row that neither `-a` nor a listed operand reaches.
        let table = rows(&o);
        assert!(
            !table.contains("/run/udev") && !table.contains("/dev/loop77"),
            "the two dummy rows of the patch must not be printed: {table}"
        );
        assert!(is_dummy("devtmpfs") && is_dummy("squashfs"));
        assert!(!is_dummy("tmpfs")); // a snap image and a device tree are not tmpfs
    }

    #[test]
    fn the_two_dummy_types_of_the_reference_build_are_dummy() {
        // Ubuntu's `treat-devtmpfs-and-squashfs-as-dummy-filesystems.patch` on the
        // reference coreutils 9.4-3ubuntu6.3 (the note on `is_dummy`): the three cases the
        // patch is about, on one table that contains a row of each type.
        //
        // 1. `-a` is `show_all_fs` (`df.c:1623-1625`): both rows, in table order, and
        //    their counters are the fixture's (`/run/udev` 65536/0/65536, `/dev/shm`
        //    8000/8000/0 → 100%).
        let all = rows(&df(&["-a", "--output=source,fstype,target"]));
        assert!(
            all.contains("udev           devtmpfs /run/udev")
                && all.contains("/dev/loop77    squashfs /dev/shm"),
            "`-a` must list both rows:\n{all}"
        );
        // 2. `-t TYPE` does not undo the dummy filter: a table of only those types is
        //    “nothing processed” — `df.c:1849` (`error (EXIT_FAILURE, 0, …)`), exit 1, no
        //    Try line, no table. Measured on GNU for `devtmpfs`: `cargo xtask gnu-run df
        //    -- -t devtmpfs` on the reference host's own table says the same.
        for t in ["devtmpfs", "squashfs"] {
            let o = df(&["-t", t]);
            assert_eq!(o.code, 1, "-t {}: {}", t, err(&o));
            assert_eq!(err(&o), "df: no file systems processed\n", "-t {}", t);
            assert_eq!(out(&o), "", "-t {} prints no table", t);
        }
        // 3. A listed file's file system counts even if it is dummy: `df.c:70`'s comment
        //    on `show_listed_fs`, the third term of `df.c:1022`.
        for (operand, row) in [
            (
                "/run/udev",
                "udev               65536     0     65536   0% /run/udev",
            ),
            (
                "/dev/shm",
                "/dev/loop77         8000  8000         0 100% /dev/shm",
            ),
        ] {
            let o = df(&[operand]);
            assert_eq!(o.code, 0, "{}: {}", operand, err(&o));
            assert_eq!(
                rows(&o),
                row,
                "{operand} shows only the file system it was given, dummy though it is"
            );
        }
    }

    #[test]
    fn a_row_that_cannot_be_measured_is_placeholders_with_a_and_dropped_without_it() {
        // `df.c:1046-1064`. The `statfs-partial` fixture has no `/` line, so the mount
        // points that only that prefix would cover answer `ENOENT`, and the row falls back
        // to the `UINTMAX_MAX` placeholders: `-` in every number and in `Use%`, and the
        // type replaced by `-` too.
        let mut fix = FIX.to_vec();
        fix[1] = ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs-partial");
        let o = run_env::<Df>(
            &["-a", "--output=source,fstype,target,size,pcent"],
            &[],
            &fix,
        );
        assert_eq!(o.code, 0, "{}", err(&o));
        let f = fields(&o);
        assert!(
            f.contains(&vec![
                "/dev/sda1".to_string(),
                "-".to_string(),
                "/".to_string(),
                "-".to_string(),
                "-".to_string()
            ]),
            "the row of `/` is still listed under `-a`, with placeholders — the type as              well: {f:?}"
        );
        // Without `-a` the same entry is dropped (`if (! show_all_fs) return;`).
        let o = run_env::<Df>(&["--output=source,target"], &[], &fix);
        let table = rows(&o);
        assert!(
            !table.contains("/dev/sda1"),
            "without -a it is not listed at all: {table}"
        );
        assert!(
            table.contains("tmpfs          /dev"),
            "the rows the fixture does answer are unaffected: {table}"
        );
    }

    #[test]
    fn the_table_of_the_machine_this_runs_on() {
        // No fakes: `gvnix_sys::sys().mounts()` and the real `statvfs`, so the `st_dev`
        // matching of `df.c:1402-1420` and the over-mounted check of `df.c:1065-1082` run
        // for real. What is asserted is what holds on any machine.
        let o = run_env::<Df>(&["--output=source,fstype,target"], &[], &[]);
        assert_eq!(o.code, 0, "{}", err(&o));
        let fields = fields(&o);
        // The device of `/` — a real one, not a pseudo file system — is listed once, whatever
        // the machine's table says about its other mounts (`df.c:1402-1420`).
        let root = fields
            .iter()
            .find(|f| f.last().map(String::as_str) == Some("/"));
        if let Some(r) = root {
            let source = r[0].as_str();
            if source.starts_with("/dev/") {
                let n = fields.iter().filter(|f| f[0] == source).count();
                assert_eq!(n, 1, "{source} is a real device and appears {n} times");
            }
        }
        // The same table through `-a`, `-l`, `-T`, and operands: the paths that touch the
        // real `stat`.
        for argv in [
            vec!["-a", "--output=source,fstype"],
            vec!["-l", "--output=source,fstype"],
            vec!["-a", "--output=source,fstype,target"],
            vec!["/", "--output=source,target"],
            vec!["-a", "--total", "/", "/dev"],
            vec!["/dev/null", "--output=source,target"],
            vec!["-h", "-H", "-i", "-T", "-a"],
        ] {
            let o = run_env::<Df>(&argv, &[], &[]);
            assert_eq!(o.code, 0, "{argv:?}: {}", err(&o));
            assert!(!rows(&o).is_empty(), "{argv:?} printed no rows");
        }
    }

    #[test]
    fn no_table_at_all_is_the_reference_s_error() {
        // `df.c:1810-1815`: the message and no table. `GVNIX_TEST_MOUNTINFO` naming a file
        // that is not there is how the test reaches the same path in the code.
        let o = run_env::<Df>(&[], &[], &[("GVNIX_TEST_MOUNTINFO", "no-such-fixture")]);
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), "");
        assert!(
            err(&o).contains("cannot read table of mounted file systems"),
            "{}",
            err(&o)
        );
    }

    #[test]
    fn a_type_with_no_rows_is_an_error_after_an_empty_table() {
        let o = df(&["-t", "nosuchtype"]);
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), "");
        assert_eq!(err(&o), "df: no file systems processed\n");
        // `-t` of a type the table holds is the same table filtered to it, and `-x` is the
        // complement; both compare the *fstype* field, not the source.
        let o = df(&["-t", "tmpfs", "--output=source,target"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(rows(&o), "tmpfs          /dev");
        let o = df(&["-x", "tmpfs", "--output=source,target"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert!(!rows(&o).contains("tmpfs "), "{}", rows(&o));
        // A type both selected and excluded is reported before any table is read, once per
        // selected type, newest first (df.c:1749-1770).
        let o = df(&["-t", "ext4", "-x", "ext4", "-t", "tmpfs", "-x", "tmpfs"]);
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), "");
        assert_eq!(
            err(&o),
            "df: file system type ‘tmpfs’ both selected and excluded\n\
             df: file system type ‘ext4’ both selected and excluded\n"
        );
    }

    #[test]
    fn inode_rows_and_their_totals() {
        // `INODES_MODE`'s column set, and the grand total of the inode columns: the total
        // row sums the rows that were *printed*, and its percentage is the same ceiling
        // (5801/166300 → 4 %).
        let o = df(&["-i", "--total"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            out(&o),
            [
                "Filesystem     Inodes IUsed  IFree IUse% Mounted on",
                "/dev/sda1       65536  5536  60000    9% /",
                "tmpfs          100000     1  99999    1% /dev",
                "server:/export    500   100    400   20% /mnt/nfs",
                "/dev/sdc9         100    50     50   50% /opt",
                "/dev/sde1          64    32     32   50% /media/My Disk",
                "/dev/sdd1          80    72      8   90% /mnt/srv",
                "server:/one        20    10     10   50% /mnt/a",
                "total          166300  5801 160499    4% -",
            ]
            .join("\n")
                + "\n"
        );
    }

    #[test]
    fn an_operand_reports_the_file_it_was_given() {
        // The `file` column holds the operand (`df.c:1448`, `get_point`); a name that is
        // not there is a soft error, and no other row replaces it.
        let o = df(&["--output=source,file,target", "/dev"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(rows(&o), "tmpfs          /dev /dev");
        let o = df(&["nope", "--output=source,target"]);
        assert_eq!(o.code, 1);
        assert_eq!(out(&o), "");
        assert_eq!(err(&o), "df: nope: No such file or directory\n");
        // Two operands on one device: one row, and the `file` of the first that resolved
        // to it (the fixture's `/dev` and `/dev/pts` are on different devices).
        let o = df(&["--output=source,file,target", "/dev", "/dev"]);
        assert_eq!(o.code, 0, "{}", err(&o));
        assert_eq!(
            rows(&o),
            "tmpfs          /dev /dev\ntmpfs          /dev /dev",
            "`df` does not merge the rows it was asked for"
        );
    }

    /// A fixture tree, removed whichever way the test ends. Docs/08 step 9 ("test scratch")
    /// asks for a `Drop` guard rather than a removal at the end of the body: the gate prints
    /// `note: tests left N entries in TMPDIR` for what a test suite leaves in the private
    /// `/tmp/gvnix-xtask-<pid>` it runs under, and `df` must not be named there. The name is
    /// this process's, so the two tests that build a table of their own do not collide.
    struct Scratch(PathBuf);

    impl std::ops::Deref for Scratch {
        type Target = Path;
        fn deref(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// A fresh `temp_dir()/<name><pid>`: created here, dropped by `Scratch`.
    fn scratch(name: &str) -> Scratch {
        let dir = std::env::temp_dir().join(format!("gvnix-df-{}{}", name, std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        std::fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    #[test]
    fn a_device_operand_named_by_a_uuid_suffix_is_resolved() {
        // `df.c:1103-1115`: with `-a`, a source that is a symlink whose name ends in a
        // 36-character UUID is replaced by what it points at. The table for this case is
        // written next to a real symlink, so the fixture is built here — in a tree the
        // `Scratch` guard removes, pass or fail.
        let dir = scratch("uuid");
        let target = dir.join("real");
        let link = dir.join("by-uuid/01234567-89ab-cdef-0123-456789abcdef");
        std::fs::create_dir_all(&target).unwrap();
        std::fs::create_dir_all(link.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let mountinfo = dir.join("mountinfo");
        std::fs::write(
            &mountinfo,
            format!(
                "1 0 8:1 / {} rw - ext4 {} rw\n2 1 8:2 / {} rw - ext4 /dev/sdx2 rw\n",
                target.display(),
                link.display(),
                dir.join("second").display()
            ),
        )
        .unwrap();
        let mp = mountinfo.to_str().unwrap().to_owned();
        let env = [
            ("GVNIX_TEST_MOUNTINFO", mp.as_str()),
            ("GVNIX_TEST_STATFS", "tests/fixtures/df/statfs"),
        ];
        let o = run_env::<Df>(&["-a", "--output=source,target"], &[], &env);
        assert_eq!(o.code, 0, "{}", err(&o));
        let td = target.display().to_string();
        let second = dir.join("second").display().to_string();
        let f = fields(&o);
        assert_eq!(
            f,
            vec![
                vec![td.clone(), td.clone()],
                vec!["/dev/sdx2".to_string(), second.clone()]
            ],
            "the UUID symlink became the device it points at, and the row next to it is \
             printed as the table gives it"
        );
    }
}

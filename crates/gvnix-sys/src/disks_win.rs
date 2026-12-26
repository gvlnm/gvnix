//! Windows drives as a mount table, and how full a volume is (desktop preview, 0.2).
//!
//! One entry per drive letter that names a volume; a `subst` letter is another name of a folder
//! and is left out, and so is an empty card reader or optical drive. A volume mounted in a folder
//! has no entry, but `statfs` of a path in it answers for that volume.

use crate::windows::{last, text, wide};
use crate::{FsStats, MountEntry};
use std::io;
use std::path::Path;
use windows_sys::Win32::NetworkManagement::WNet::WNetGetConnectionW;
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDiskFreeSpaceW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    GetVolumePathNameW, QueryDosDeviceW,
};

/// `GetDriveTypeW`'s answers that matter here.
const NO_ROOT: u32 = 1;
const REMOTE: u32 = 4;

struct Volume {
    serial: u32,
    name_max: u32,
    fstype: String,
}

fn volume(root: &[u16]) -> io::Result<Volume> {
    let (mut serial, mut name_max, mut flags) = (0, 0, 0);
    let mut fs = [0u16; 64];
    // SAFETY: `root` ends with a NUL; the numbers and `fs` are places to write to, `fs` with its
    // size; the label is not asked for.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            std::ptr::null_mut(),
            0,
            &mut serial,
            &mut name_max,
            &mut flags,
            fs.as_mut_ptr(),
            64,
        )
    };
    if ok == 0 {
        return Err(last());
    }
    Ok(Volume {
        serial,
        name_max,
        fstype: text(&fs).to_ascii_lowercase(),
    })
}

/// Where a network drive's letter leads (`\\server\share`), as remembered: no server is asked.
fn share(drive: &[u16]) -> Option<String> {
    let mut b = vec![0u16; 1024];
    let mut n = 1024;
    // SAFETY: `drive` ends with a NUL and `b` has the `n` units the call may write.
    let r = unsafe { WNetGetConnectionW(drive.as_ptr(), b.as_mut_ptr(), &mut n) };
    (r == 0).then(|| text(&b)).filter(|s| s.starts_with(r"\\"))
}

/// Whether the letter is `subst`'s: its device is then a path.
fn is_subst(drive: &[u16]) -> bool {
    let mut b = vec![0u16; 1024];
    // SAFETY: as `share`.
    let n = unsafe { QueryDosDeviceW(drive.as_ptr(), b.as_mut_ptr(), 1024) };
    n != 0 && text(&b).starts_with(r"\??\")
}

pub fn mounts() -> io::Result<Vec<MountEntry>> {
    // SAFETY: no arguments.
    let letters = unsafe { GetLogicalDrives() };
    if letters == 0 {
        return Err(last());
    }
    let mut out = Vec::new();
    for (i, c) in ('A'..='Z').enumerate() {
        if letters & (1 << i) == 0 {
            continue;
        }
        let (drive, root) = (format!("{c}:"), format!("{c}:\\"));
        let (drive_w, root_w) = (wide(&drive), wide(&root));
        // SAFETY: `root_w` ends with a NUL.
        let kind = unsafe { GetDriveTypeW(root_w.as_ptr()) };
        if kind <= NO_ROOT || is_subst(&drive_w) {
            continue;
        }
        let (source, fstype, serial) = if kind == REMOTE {
            // a server that is away would hold up everybody who only asks for the table
            let s = share(&drive_w).unwrap_or_else(|| r"\\?".to_string());
            (s, "cifs".to_string(), 0)
        } else {
            match volume(&root_w) {
                Ok(v) => (drive, v.fstype, v.serial),
                Err(_) => continue, // no disk in it
            }
        };
        out.push(MountEntry {
            id: i as u64 + 1,
            parent: 0,
            // the letter too: a copied disk has its original's number
            dev: (i as u64 + 1, serial.into()),
            root: b"/".to_vec(),
            target: root.into_bytes(),
            options: String::new(),
            fstype,
            source: source.into_bytes(),
            super_options: String::new(),
        });
    }
    Ok(out)
}

/// The root of the volume that holds `p`, with a capital drive letter.
fn root_of(p: &Path) -> io::Result<String> {
    // the call below answers for a path that does not exist, too
    std::fs::symlink_metadata(p)?;
    let full = std::path::absolute(p)?;
    let w = wide(full.as_os_str());
    let mut b = vec![0u16; w.len().max(260) + 1];
    // SAFETY: `w` ends with a NUL and `b` has the size given.
    if unsafe { GetVolumePathNameW(w.as_ptr(), b.as_mut_ptr(), b.len() as u32) } == 0 {
        return Err(last());
    }
    let s = text(&b);
    let s = match s.strip_prefix(r"\\?\") {
        Some(r) if r.as_bytes().get(1) == Some(&b':') => r.to_string(),
        _ => s,
    };
    let mut c = s.chars();
    Ok(match (c.next(), c.next()) {
        (Some(a), Some(':')) => format!("{}:{}", a.to_ascii_uppercase(), c.as_str()),
        _ => s,
    })
}

pub fn statfs(p: &Path) -> io::Result<FsStats> {
    let root = root_of(p)?;
    let w = wide(&root);
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: `w` ends with a NUL; three places to write to.
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } == 0 {
        return Err(last());
    }
    let (mut per, mut bytes, mut f, mut t) = (0u32, 0u32, 0u32, 0u32);
    // SAFETY: as above, four places.
    let ok = unsafe { GetDiskFreeSpaceW(w.as_ptr(), &mut per, &mut bytes, &mut f, &mut t) };
    let unit = match u64::from(per) * u64::from(bytes) {
        n if ok != 0 && n != 0 => n,
        _ => 4096,
    };
    let v = volume(&w).ok();
    Ok(FsStats {
        block_size: unit,
        blocks: total / unit,
        blocks_free: free / unit,
        blocks_avail: avail / unit,
        // Windows does not count files; 0 of 0 is what Linux says for such a file system
        files: 0,
        files_free: 0,
        io_size: unit,
        fsid: v.as_ref().map(|v| v.serial.into()),
        name_max: v.as_ref().map(|v| v.name_max.into()),
        fs_type: None,
        mount_point: Some(root.into_bytes()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_temporary_folder_is_on_a_listed_drive() {
        let t = std::env::temp_dir();
        let s = statfs(&t).unwrap();
        assert!(s.blocks > s.blocks_free && s.blocks_free >= s.blocks_avail);
        assert!(s.block_size.is_power_of_two());
        let table = mounts().unwrap();
        let at = s.mount_point.unwrap();
        let m = table.iter().find(|m| m.target == at).unwrap();
        assert_eq!(m.fstype, "ntfs");
        assert_eq!((m.source.len(), m.source.get(1)), (2, Some(&b':')));
        // however the path is written
        let lower = t.to_str().unwrap().to_lowercase();
        assert_eq!(
            statfs(Path::new(&lower)).unwrap().mount_point,
            Some(at.clone())
        );
        let long = std::fs::canonicalize(&t).unwrap();
        assert_eq!(statfs(&long).unwrap().mount_point, Some(at));
    }

    #[test]
    fn no_file_no_answer() {
        let p = std::env::temp_dir().join("gvnix-no-such-file");
        assert_eq!(statfs(&p).unwrap_err().kind(), io::ErrorKind::NotFound);
    }
}

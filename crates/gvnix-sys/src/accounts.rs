//! Users, groups, the process's ids and the mount table (`id`, `df`; api-0.46): the
//! types, and the parsers of the files they come from (`/etc/passwd`, `/etc/group`,
//! `/proc/self/mountinfo`), which the test fakes use too.

/// The real and effective ids of the process and its supplementary groups.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessIds {
    pub uid: u32,
    pub euid: u32,
    pub gid: u32,
    pub egid: u32,
    /// `getgroups(2)`, in the order the kernel gives them.
    pub groups: Vec<u32>,
}

/// A user (`struct passwd`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passwd {
    pub name: String,
    pub uid: u32,
    /// The login group.
    pub gid: u32,
    pub gecos: String,
    pub home: String,
    pub shell: String,
}

/// A group (`struct group`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupEntry {
    pub name: String,
    pub gid: u32,
    pub members: Vec<String>,
}

/// One mounted file system (a line of `/proc/self/mountinfo`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MountEntry {
    pub id: u64,
    pub parent: u64,
    /// `major:minor` of the device.
    pub dev: (u64, u64),
    /// The mount's root within its file system.
    pub root: Vec<u8>,
    /// Where it is mounted.
    pub target: Vec<u8>,
    pub options: String,
    pub fstype: String,
    /// The device or source (`/dev/sda1`, `tmpfs`, `server:/export`).
    pub source: Vec<u8>,
    pub super_options: String,
}

/// mountinfo's octal escapes (`\040` is a space).
fn unescape(b: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && b.len() >= i + 4
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            let v = (b[i + 1] - b'0') * 64 + (b[i + 2] - b'0') * 8 + (b[i + 3] - b'0');
            out.push(v);
            i += 4;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// Parses `/proc/self/mountinfo` (proc(5)); malformed lines are skipped.
pub fn parse_mountinfo(text: &[u8]) -> Vec<MountEntry> {
    let mut v = Vec::new();
    for line in text.split(|&c| c == b'\n') {
        let f: Vec<&[u8]> = line.split(|&c| c == b' ').collect();
        let Some(sep) = f.iter().position(|x| *x == b"-") else {
            continue;
        };
        if sep < 6 || f.len() < sep + 3 {
            continue;
        }
        let num = |b: &[u8]| {
            std::str::from_utf8(b)
                .ok()
                .and_then(|s| s.parse::<u64>().ok())
        };
        let (Some(id), Some(parent)) = (num(f[0]), num(f[1])) else {
            continue;
        };
        let dev = std::str::from_utf8(f[2])
            .ok()
            .and_then(|s| s.split_once(':'))
            .and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
            .unwrap_or((0, 0));
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        v.push(MountEntry {
            id,
            parent,
            dev,
            root: unescape(f[3]),
            target: unescape(f[4]),
            options: text(f[5]),
            fstype: text(f[sep + 1]),
            source: unescape(f[sep + 2]),
            super_options: f.get(sep + 3).map(|b| text(b)).unwrap_or_default(),
        });
    }
    v
}

fn fields(line: &[u8]) -> Vec<String> {
    line.split(|&c| c == b':')
        .map(|f| String::from_utf8_lossy(f).into_owned())
        .collect()
}

fn usable(line: &[u8]) -> bool {
    line.first()
        .is_some_and(|&b| b != b'#' && b != b'+' && b != b'-')
}

/// Parses an `/etc/passwd`-format file.
pub fn parse_passwd(text: &[u8]) -> Vec<Passwd> {
    text.split(|&c| c == b'\n')
        .filter(|l| usable(l))
        .filter_map(|l| {
            let f = fields(l);
            if f.len() < 4 || f[0].is_empty() {
                return None;
            }
            Some(Passwd {
                name: f[0].clone(),
                uid: f[2].parse().ok()?,
                gid: f[3].parse().ok()?,
                gecos: f.get(4).cloned().unwrap_or_default(),
                home: f.get(5).cloned().unwrap_or_default(),
                shell: f.get(6).cloned().unwrap_or_default(),
            })
        })
        .collect()
}

/// Parses an `/etc/group`-format file.
pub fn parse_group(text: &[u8]) -> Vec<GroupEntry> {
    text.split(|&c| c == b'\n')
        .filter(|l| usable(l))
        .filter_map(|l| {
            let f = fields(l);
            if f.len() < 3 || f[0].is_empty() {
                return None;
            }
            Some(GroupEntry {
                name: f[0].clone(),
                gid: f[2].parse().ok()?,
                members: f
                    .get(3)
                    .map(|m| {
                        m.split(',')
                            .filter(|s| !s.is_empty())
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default(),
            })
        })
        .collect()
}

/// `getgrouplist(3)` over a group database: `gid` first, then every other group that
/// lists `name` as a member, in file order, without repeats.
pub fn grouplist(groups: &[GroupEntry], name: &str, gid: u32) -> Vec<u32> {
    let mut v = vec![gid];
    for g in groups {
        if g.members.iter().any(|m| m == name) && !v.contains(&g.gid) {
            v.push(g.gid);
        }
    }
    v
}

/// The mount holding absolute path `p` by name: the entry whose target is the longest
/// whole-component prefix of `p`, the later one on a tie (a mount over another). `df FILE`
/// uses it with the test fakes, where device numbers cannot match.
pub fn mount_for_path<'a>(mounts: &'a [MountEntry], p: &std::path::Path) -> Option<&'a MountEntry> {
    let comps = |b: &'a [u8]| b.split(|&c| c == b'/').filter(|c| !c.is_empty());
    let path: Vec<&[u8]> = p
        .as_os_str()
        .as_encoded_bytes()
        .split(|&c| c == b'/')
        .filter(|c| !c.is_empty())
        .collect();
    mounts
        .iter()
        .filter(|m| {
            let t: Vec<&[u8]> = comps(&m.target).collect();
            path.starts_with(&t)
        })
        .max_by_key(|m| comps(&m.target).count())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mountinfo_lines() {
        let t = b"22 1 8:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw\n\
                  30 22 0:25 / /mnt/my\\040disk rw - tmpfs tmpfs rw,size=10k\nbad line\n";
        let m = parse_mountinfo(t);
        assert_eq!(m.len(), 2);
        assert_eq!((m[0].id, m[0].parent, m[0].dev), (22, 1, (8, 1)));
        assert_eq!(
            (m[0].fstype.as_str(), m[0].source.as_slice()),
            ("ext4", &b"/dev/sda1"[..])
        );
        assert_eq!(m[1].target, b"/mnt/my disk");
        assert_eq!(m[1].super_options, "rw,size=10k");
    }

    #[test]
    fn passwd_group_and_lists() {
        let p = parse_passwd(
            b"root:x:0:0:root:/root:/bin/sh\n# c\nme:x:1000:1000:Me:/h:/bin/sh\nbad\n",
        );
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].name.as_str(), p[1].uid, p[1].gid), ("me", 1000, 1000));
        let g = parse_group(b"root:x:0:\nme:x:1000:\nsudo:x:27:me,other\nadm:x:4:me\n");
        assert_eq!(g[2].members, ["me", "other"]);
        assert_eq!(grouplist(&g, "me", 1000), [1000, 27, 4]);
        assert_eq!(grouplist(&g, "root", 0), [0]);
    }

    #[test]
    fn mount_for_path_takes_the_deepest_and_latest() {
        let m = parse_mountinfo(
            b"1 0 8:1 / / rw - ext4 a rw\n2 1 8:2 / /home rw - ext4 b rw\n\
              3 1 8:3 / /home rw - ext4 c rw\n4 1 8:4 / /ho rw - ext4 d rw\n",
        );
        let at = |p: &str| mount_for_path(&m, std::path::Path::new(p)).map(|e| e.id);
        assert_eq!(at("/home/x/y"), Some(3));
        assert_eq!(at("/house"), Some(1));
        assert_eq!(at("/"), Some(1));
        assert_eq!(mount_for_path(&[], std::path::Path::new("/")), None);
    }
}

use super::{FileId, program_name};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::{FileTypeExt, MetadataExt};

const LISTENING: &str = "0A";

pub(crate) fn inspectable_pids() -> io::Result<HashSet<u32>> {
    let mut pids = HashSet::new();
    for entry in fs::read_dir("/proc")? {
        if let Some(pid) = entry?
            .file_name()
            .to_str()
            .and_then(|name| name.parse().ok())
        {
            pids.insert(pid);
        }
    }
    if pids.contains(&std::process::id()) {
        Ok(pids)
    } else {
        Err(io::Error::other("/proc does not list this process"))
    }
}

fn exited(error: &io::Error) -> bool {
    error.kind() == ErrorKind::NotFound || error.raw_os_error() == Some(libc::ESRCH)
}

fn descriptors(pid: u32) -> io::Result<Vec<fs::Metadata>> {
    let entries = match fs::read_dir(format!("/proc/{pid}/fd")) {
        Ok(entries) => entries,
        Err(error) if exited(&error) || error.kind() == ErrorKind::PermissionDenied => {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in entries {
        match entry {
            Ok(entry) => found.extend(fs::metadata(entry.path())),
            Err(error) if exited(&error) => break,
            Err(error) => return Err(error),
        }
    }
    Ok(found)
}

pub(crate) fn open_files(pid: u32) -> io::Result<HashSet<FileId>> {
    Ok(descriptors(pid)?
        .into_iter()
        .map(|metadata| FileId {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
        .collect())
}

pub(crate) fn tcp_listener(pids: &HashSet<u32>) -> bool {
    let listening: HashSet<u64> = ["/proc/net/tcp", "/proc/net/tcp6"]
        .into_iter()
        .filter_map(|path| fs::read_to_string(path).ok())
        .flat_map(|table| {
            table
                .lines()
                .skip(1)
                .filter_map(listening_inode)
                .collect::<Vec<_>>()
        })
        .collect();
    !listening.is_empty()
        && pids.iter().any(|pid| {
            descriptors(*pid).is_ok_and(|found| {
                found.iter().any(|metadata| {
                    metadata.file_type().is_socket() && listening.contains(&metadata.ino())
                })
            })
        })
}

fn listening_inode(line: &str) -> Option<u64> {
    let fields: Vec<&str> = line.split_whitespace().collect();
    if *fields.get(3)? == LISTENING {
        fields.get(9)?.parse().ok()
    } else {
        None
    }
}

pub(crate) fn descendants(roots: &HashSet<u32>) -> io::Result<HashSet<u32>> {
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for pid in inspectable_pids()? {
        match parent(pid) {
            Ok(Some(parent)) => children.entry(parent).or_default().push(pid),
            Ok(None) => {}
            Err(error) if error.kind() == ErrorKind::PermissionDenied => {}
            Err(error) => return Err(error),
        }
    }
    let mut found = roots.clone();
    let mut queue: Vec<u32> = roots.iter().copied().collect();
    while let Some(pid) = queue.pop() {
        for child in children.remove(&pid).unwrap_or_default() {
            if found.insert(child) {
                queue.push(child);
            }
        }
    }
    Ok(found)
}

struct Status {
    zombie: bool,
    parent: u32,
}

fn status(pid: u32) -> io::Result<Option<Status>> {
    let stat = match fs::read(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if exited(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    String::from_utf8_lossy(&stat)
        .rsplit_once(')')
        .and_then(|(_, fields)| {
            let mut fields = fields.split_whitespace();
            Some(Status {
                zombie: fields.next()? == "Z",
                parent: fields.next()?.parse().ok()?,
            })
        })
        .map(Some)
        .ok_or_else(|| io::Error::other(format!("/proc/{pid}/stat has no parent")))
}

pub(crate) fn parent(pid: u32) -> io::Result<Option<u32>> {
    Ok(status(pid)?.map(|status| status.parent))
}

pub(crate) fn program(pid: u32) -> Option<String> {
    if status(pid).ok()??.zombie {
        return None;
    }
    fs::read(format!("/proc/{pid}/comm"))
        .ok()
        .map(|name| program_name(String::from_utf8_lossy(&name).trim_end()))
}

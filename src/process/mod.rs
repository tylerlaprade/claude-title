#[cfg(target_os = "macos")]
mod libproc;
#[cfg(target_os = "macos")]
use libproc as system;
#[cfg(not(target_os = "macos"))]
mod procfs;
#[cfg(not(target_os = "macos"))]
use procfs as system;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(crate) use system::{descendants, inspectable_pids, open_files, parent, program, tcp_listener};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) struct FileId {
    device: u64,
    inode: u64,
}

impl FileId {
    pub(crate) fn of(path: &Path) -> io::Result<Self> {
        fs::metadata(path).map(|metadata| Self {
            device: metadata.dev(),
            inode: metadata.ino(),
        })
    }
}

pub(crate) fn ancestor(mut pid: u32, wanted: impl Fn(u32) -> bool) -> anyhow::Result<Option<u32>> {
    let mut visited = HashSet::new();
    while visited.insert(pid) {
        if wanted(pid) {
            return Ok(Some(pid));
        }
        if pid <= 1 {
            return Ok(None);
        }
        pid = parent(pid)?
            .ok_or_else(|| anyhow::anyhow!("session process disappeared during terminal lookup"))?;
    }
    anyhow::bail!("process ancestry contains a cycle");
}

fn program_name(command: &str) -> String {
    command
        .rsplit('/')
        .next()
        .unwrap_or(command)
        .trim_start_matches('-')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn a_finished_process_awaiting_its_parent_has_no_program() {
        let mut finished = Command::new("true").spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        while program(finished.id()).is_some() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
        finished.wait().unwrap();
    }

    #[test]
    fn a_process_descends_from_its_parent() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        let own = std::process::id();
        let family = descendants(&HashSet::from([own])).unwrap();
        let found = ancestor(child.id(), |pid| pid == own).unwrap();
        let name = program(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(family.contains(&child.id()));
        assert_eq!(found, Some(own));
        assert_eq!(name.as_deref(), Some("sleep"));
    }
}

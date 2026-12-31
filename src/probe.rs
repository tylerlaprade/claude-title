use crate::process::{self, FileId};
use std::collections::{HashMap, HashSet};
use std::env;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(2);

pub enum ShellProbe {
    /// Runs until killed — a listening socket, or nothing but shells and a
    /// `tail` — so it will never wake the session.
    Endless,
    Running,
    /// The task's output file exists but no process holds it open anymore.
    Gone,
    /// The task's output file cannot be found, so nothing can be said.
    Unknown,
}

// A background shell's processes are found through the task output file, not
// the command text: Claude Code redirects the shell's stdout and stderr to
// <tasks root>/<project>/<session>/tasks/<task id>.output, and every process
// in the tree inherits those descriptors. Command text cannot identify the
// processes — the spawn wrapper rewrites quotes, ps escapes control
// characters, and one command's text can embed another's. The lookup is
// scoped to the session so another session's same-named task can never
// decide this one's verdict.
#[must_use]
pub fn tasks(session_id: &str, task_ids: &[String]) -> Vec<ShellProbe> {
    Prober::default().tasks(session_id, task_ids)
}

type Answer = (Scanner, Vec<ShellProbe>);

enum Scan {
    Ready(Scanner),
    Running(Receiver<Answer>),
}

pub struct Prober {
    scan: Option<Scan>,
    patience: Duration,
}

impl Default for Prober {
    fn default() -> Self {
        Self::new(Scanner::default(), PATIENCE)
    }
}

impl Prober {
    fn new(scanner: Scanner, patience: Duration) -> Self {
        Self {
            scan: Some(Scan::Ready(scanner)),
            patience,
        }
    }

    pub fn tasks(&mut self, session_id: &str, task_ids: &[String]) -> Vec<ShellProbe> {
        self.tasks_within(tasks_root(), session_id, task_ids)
    }

    fn tasks_within(
        &mut self,
        root: PathBuf,
        session_id: &str,
        task_ids: &[String],
    ) -> Vec<ShellProbe> {
        let scanner = match self.scan.take() {
            Some(Scan::Ready(scanner)) => scanner,
            Some(Scan::Running(answer)) => match answer.try_recv() {
                Ok((scanner, _)) => scanner,
                Err(mpsc::TryRecvError::Empty) => {
                    self.scan = Some(Scan::Running(answer));
                    return unknown(task_ids);
                }
                Err(mpsc::TryRecvError::Disconnected) => Scanner::default(),
            },
            None => Scanner::default(),
        };
        let answer = scanner.start(root, session_id.to_string(), task_ids.to_vec());
        match answer.recv_timeout(self.patience) {
            Ok((scanner, verdicts)) => {
                self.scan = Some(Scan::Ready(scanner));
                verdicts
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.scan = Some(Scan::Running(answer));
                unknown(task_ids)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => unknown(task_ids),
        }
    }
}

fn unknown(task_ids: &[String]) -> Vec<ShellProbe> {
    task_ids.iter().map(|_| ShellProbe::Unknown).collect()
}

type OpenFiles = Box<dyn FnMut(u32) -> io::Result<HashSet<FileId>> + Send>;

struct Scanner {
    open_files: OpenFiles,
    examined: HashSet<u32>,
    holders: HashMap<FileId, HashSet<u32>>,
}

impl Default for Scanner {
    fn default() -> Self {
        Self {
            open_files: Box::new(process::open_files),
            examined: HashSet::new(),
            holders: HashMap::new(),
        }
    }
}

impl Scanner {
    fn start(
        mut self,
        root: PathBuf,
        session_id: String,
        task_ids: Vec<String>,
    ) -> Receiver<Answer> {
        let (sender, answer) = mpsc::channel();
        let _ = thread::Builder::new().spawn(move || {
            let verdicts = self.tasks_under(&root, &session_id, &task_ids);
            let _ = sender.send((self, verdicts));
        });
        answer
    }

    fn tasks_under(
        &mut self,
        root: &Path,
        session_id: &str,
        task_ids: &[String],
    ) -> Vec<ShellProbe> {
        let outputs: Vec<HashSet<FileId>> = task_ids
            .iter()
            .map(|task_id| {
                if path_safe(session_id) && path_safe(task_id) {
                    task_outputs(root, session_id, task_id)
                        .iter()
                        .filter_map(|output| FileId::of(output).ok())
                        .collect()
                } else {
                    HashSet::new()
                }
            })
            .collect();
        let every_process_answered = self.refresh_holders(&outputs);
        outputs
            .iter()
            .map(|files| {
                let holders = self.holders_of(files);
                if !holders.is_empty() {
                    verdict(&holders)
                } else if files.is_empty() || !every_process_answered {
                    ShellProbe::Unknown
                } else {
                    ShellProbe::Gone
                }
            })
            .collect()
    }

    fn holders_of(&self, files: &HashSet<FileId>) -> HashSet<u32> {
        files
            .iter()
            .filter_map(|file| self.holders.get(file))
            .flatten()
            .copied()
            .collect()
    }

    fn refresh_holders(&mut self, outputs: &[HashSet<FileId>]) -> bool {
        let wanted: HashSet<FileId> = outputs.iter().flatten().copied().collect();
        if wanted.is_empty() {
            return true;
        }
        let known: HashSet<u32> = self.holders.drain().flat_map(|(_, pids)| pids).collect();
        let Ok(running) = process::inspectable_pids() else {
            self.examined.clear();
            return false;
        };
        let (settled, unsettled): (Vec<u32>, Vec<u32>) = running
            .iter()
            .partition(|pid| self.examined.contains(pid) && !known.contains(pid));
        self.examined = running;
        let mut every_process_answered = self.examine(&unsettled, &wanted);
        if self.any_unheld(outputs) {
            every_process_answered &= self.examine(&settled, &wanted);
        }
        while every_process_answered && self.any_unheld(outputs) {
            let Ok(running) = process::inspectable_pids() else {
                return false;
            };
            let newcomers: Vec<u32> = running.difference(&self.examined).copied().collect();
            if newcomers.is_empty() {
                break;
            }
            self.examined.extend(&newcomers);
            every_process_answered &= self.examine(&newcomers, &wanted);
        }
        every_process_answered
    }

    fn any_unheld(&self, outputs: &[HashSet<FileId>]) -> bool {
        outputs
            .iter()
            .any(|files| !files.is_empty() && self.holders_of(files).is_empty())
    }

    fn examine(&mut self, pids: &[u32], wanted: &HashSet<FileId>) -> bool {
        let mut every_process_answered = true;
        for pid in pids {
            if let Ok(files) = (self.open_files)(*pid) {
                for file in files.intersection(wanted) {
                    self.holders.entry(*file).or_default().insert(*pid);
                }
            } else {
                every_process_answered = false;
                self.examined.remove(pid);
            }
        }
        every_process_answered
    }
}

fn verdict(holders: &HashSet<u32>) -> ShellProbe {
    let tree = process::descendants(holders);
    if process::tcp_listener(tree.as_ref().unwrap_or(holders))
        || tree.is_ok_and(|tree| bare_tail(&tree))
    {
        ShellProbe::Endless
    } else {
        ShellProbe::Running
    }
}

fn path_safe(value: &str) -> bool {
    !value.is_empty()
        && value
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '-' | '_'))
}

fn tasks_root() -> PathBuf {
    match env::var_os("CLAUDE_TITLE_TASKS_ROOT") {
        Some(root) => PathBuf::from(root),
        None => claude_temporary_folder(cfg!(target_os = "macos"), |name| env::var_os(name))
            .join(format!("claude-{}", unsafe { libc::getuid() })),
    }
}

fn claude_temporary_folder(macos: bool, variable: impl Fn(&str) -> Option<OsString>) -> PathBuf {
    let names: &[&str] = if macos {
        &["CLAUDE_CODE_TMPDIR"]
    } else {
        &["CLAUDE_CODE_TMPDIR", "TMPDIR", "TMP", "TEMP"]
    };
    names
        .iter()
        .filter_map(|name| variable(name))
        .find(|folder| !folder.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from)
}

fn task_outputs(root: &Path, session_id: &str, task_id: &str) -> Vec<PathBuf> {
    let file_name = format!("{task_id}.output");
    let mut outputs = Vec::new();
    let Ok(projects) = fs::read_dir(root) else {
        return outputs;
    };
    for project in projects.flatten() {
        let candidate = project
            .path()
            .join(session_id)
            .join("tasks")
            .join(&file_name);
        if candidate.is_file() {
            outputs.push(candidate);
        }
    }
    outputs
}

// A bare log tail never exits, so it must not hold the waiting title. But
// `tail -f log | grep -m1 done` is awaited — the shell exits when grep
// matches — so the tree must hold nothing beyond shells and tails.
fn bare_tail(tree: &HashSet<u32>) -> bool {
    let mut saw_tail = false;
    for pid in tree {
        match process::program(*pid).as_deref() {
            Some("tail") => saw_tail = true,
            Some("sh" | "bash" | "zsh" | "dash" | "fish" | "ksh") => {}
            _ => return false,
        }
    }
    saw_tail
}

pub(crate) fn terminal_ancestor(pid: u32, terminal: &str) -> anyhow::Result<Option<u32>> {
    process::ancestor(pid, |candidate| {
        process::program(candidate).is_some_and(|program| program == terminal)
    })
}

pub(crate) fn descends_from(pid: u32, ancestor: u32) -> anyhow::Result<bool> {
    Ok(process::ancestor(pid, |candidate| candidate == ancestor)?.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::process::{Child, Command, Stdio};

    struct ChildGuard(Child);

    impl Drop for ChildGuard {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn probe_one(root: &Path, session_id: &str, task_id: &str) -> ShellProbe {
        probe_again(&mut Scanner::default(), root, session_id, task_id)
    }

    fn probe_again(
        scanner: &mut Scanner,
        root: &Path,
        session_id: &str,
        task_id: &str,
    ) -> ShellProbe {
        scanner
            .tasks_under(root, session_id, &[task_id.to_string()])
            .pop()
            .unwrap()
    }

    fn becomes(expected: &ShellProbe, mut probe: impl FnMut() -> ShellProbe) -> bool {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while std::mem::discriminant(&probe()) != std::mem::discriminant(expected) {
            if std::time::Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(50));
        }
        true
    }

    fn plant(root: &Path, task_id: &str) -> PathBuf {
        let tasks = root.join("project").join("session").join("tasks");
        fs::create_dir_all(&tasks).unwrap();
        let path = tasks.join(format!("{task_id}.output"));
        File::create(&path).unwrap();
        path
    }

    #[test]
    fn missing_output_file_is_unknown() {
        let root = tempfile::tempdir().unwrap();
        assert!(matches!(
            probe_one(root.path(), "session", "absent1"),
            ShellProbe::Unknown
        ));
    }

    #[test]
    fn suspicious_task_ids_are_unknown() {
        let root = tempfile::tempdir().unwrap();
        assert!(matches!(
            probe_one(root.path(), "session", "../escape"),
            ShellProbe::Unknown
        ));
        assert!(matches!(
            probe_one(root.path(), "session", ""),
            ShellProbe::Unknown
        ));
    }

    #[test]
    fn unheld_output_file_is_gone() {
        let root = tempfile::tempdir().unwrap();
        plant(root.path(), "finished1");
        assert!(becomes(&ShellProbe::Gone, || probe_one(
            root.path(),
            "session",
            "finished1"
        )));
    }

    #[test]
    fn another_sessions_same_named_task_is_not_consulted() {
        let root = tempfile::tempdir().unwrap();
        plant(root.path(), "shared1");
        let foreign = root.path().join("project").join("other").join("tasks");
        fs::create_dir_all(&foreign).unwrap();
        let foreign_output = foreign.join("shared1.output");
        let holder = ChildGuard(
            Command::new("sleep")
                .arg("30")
                .stdin(Stdio::null())
                .stdout(File::create(&foreign_output).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let gone = becomes(&ShellProbe::Gone, || {
            probe_one(root.path(), "session", "shared1")
        });
        drop(holder);
        assert!(gone);
    }

    #[test]
    fn bare_tail_is_endless() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("app.log");
        File::create(&log).unwrap();
        let path = plant(root.path(), "tailed1");
        let holder = ChildGuard(
            Command::new("tail")
                .arg("-f")
                .arg(&log)
                .stdin(Stdio::null())
                .stdout(File::create(&path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let probed = probe_one(root.path(), "session", "tailed1");
        drop(holder);
        assert!(matches!(probed, ShellProbe::Endless));
    }

    #[test]
    fn tail_piped_into_a_matcher_is_awaited() {
        let root = tempfile::tempdir().unwrap();
        let log = root.path().join("app.log");
        File::create(&log).unwrap();
        let path = plant(root.path(), "tailwait1");
        let holder = ChildGuard(
            Command::new("sh")
                .args(["-c", &format!("tail -f {} | grep -m1 zzz", log.display())])
                .stdin(Stdio::null())
                .stdout(File::create(&path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let awaited = becomes(&ShellProbe::Running, || {
            probe_one(root.path(), "session", "tailwait1")
        });
        drop(holder);
        assert!(awaited);
    }

    #[test]
    fn listening_descendant_of_the_holder_is_endless() {
        let root = tempfile::tempdir().unwrap();
        let path = plant(root.path(), "nested1");
        // Both streams redirected away: the sh wrapper alone holds the file,
        // so the socket is reachable only through descent. The trailing `:`
        // keeps sh from exec-replacing itself with python.
        let holder = ChildGuard(
            Command::new("sh")
                .args([
                    "-c",
                    r#"python3 -c 'import socket,time; s=socket.socket(); s.bind(("127.0.0.1",0)); s.listen(1); time.sleep(30)' > /dev/null 2>&1; :"#,
                ])
                .stdin(Stdio::null())
                .stdout(File::create(&path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let endless = becomes(&ShellProbe::Endless, || {
            probe_one(root.path(), "session", "nested1")
        });
        drop(holder);
        assert!(endless);
    }

    #[test]
    fn held_output_file_without_sockets_is_running() {
        let root = tempfile::tempdir().unwrap();
        let path = plant(root.path(), "busy1");
        let holder = ChildGuard(
            Command::new("sleep")
                .arg("30")
                .stdin(Stdio::null())
                .stdout(File::create(&path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let probed = probe_one(root.path(), "session", "busy1");
        drop(holder);
        assert!(matches!(probed, ShellProbe::Running));
    }

    fn hold(path: &Path) -> ChildGuard {
        ChildGuard(
            Command::new("sleep")
                .arg("30")
                .stdin(Stdio::null())
                .stdout(File::options().append(true).open(path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    #[test]
    fn a_task_that_ends_is_gone() {
        let root = tempfile::tempdir().unwrap();
        let holder = hold(&plant(root.path(), "ends1"));
        let mut scanner = Scanner::default();
        let before = probe_again(&mut scanner, root.path(), "session", "ends1");
        drop(holder);
        assert!(matches!(before, ShellProbe::Running));
        assert!(becomes(&ShellProbe::Gone, || probe_again(
            &mut scanner,
            root.path(),
            "session",
            "ends1"
        )));
    }

    #[test]
    fn a_task_that_hands_its_file_to_a_child_keeps_running() {
        let root = tempfile::tempdir().unwrap();
        let path = plant(root.path(), "handed1");
        let mut parent = ChildGuard(
            Command::new("sh")
                .args(["-c", "read -r line; sleep 30 & echo $!"])
                .stdin(Stdio::piped())
                .stdout(File::create(&path).unwrap())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut scanner = Scanner::default();
        let before = probe_again(&mut scanner, root.path(), "session", "handed1");
        drop(parent.0.stdin.take());
        parent.0.wait().unwrap();
        let after = probe_again(&mut scanner, root.path(), "session", "handed1");
        let child: i32 = fs::read_to_string(&path).unwrap().trim().parse().unwrap();
        unsafe { libc::kill(child, libc::SIGKILL) };
        assert!(matches!(before, ShellProbe::Running));
        assert!(matches!(after, ShellProbe::Running));
        assert!(becomes(&ShellProbe::Gone, || probe_again(
            &mut scanner,
            root.path(),
            "session",
            "handed1"
        )));
    }

    #[test]
    fn a_task_that_hands_its_file_over_during_the_probe_keeps_running() {
        let root = tempfile::tempdir().unwrap();
        let path = plant(root.path(), "midprobe1");
        let first = hold(&path);
        let first_pid = first.0.id();
        let mut handing_over = Some(first);
        let heir = std::sync::Arc::new(std::sync::Mutex::new(None));
        let handed_to = heir.clone();
        let mut scanner = Scanner {
            open_files: Box::new(move |pid| {
                if pid == first_pid && handing_over.is_some() {
                    *handed_to.lock().unwrap() = Some(hold(&path));
                    drop(handing_over.take());
                }
                process::open_files(pid)
            }),
            ..Scanner::default()
        };
        let probed = probe_again(&mut scanner, root.path(), "session", "midprobe1");
        assert!(heir.lock().unwrap().take().is_some());
        assert!(matches!(probed, ShellProbe::Running));
    }

    #[test]
    fn a_reused_pid_does_not_keep_a_finished_task_running() {
        let root = tempfile::tempdir().unwrap();
        let file = FileId::of(&plant(root.path(), "reused1")).unwrap();
        let stranger = hold(&plant(root.path(), "stranger1"));
        let pid = stranger.0.id();
        let mut scanner = Scanner::default();
        scanner.examined.insert(pid);
        scanner.holders.insert(file, HashSet::from([pid]));
        let gone = becomes(&ShellProbe::Gone, || {
            probe_again(&mut scanner, root.path(), "session", "reused1")
        });
        drop(stranger);
        assert!(gone);
    }

    #[test]
    fn a_probe_that_fails_is_unknown_until_it_works_again() {
        let root = tempfile::tempdir().unwrap();
        let holder = hold(&plant(root.path(), "failing1"));
        let mut scanner = Scanner::default();
        let before = probe_again(&mut scanner, root.path(), "session", "failing1");
        scanner.open_files = Box::new(|_| Err(io::Error::other("the kernel did not answer")));
        let failed = probe_again(&mut scanner, root.path(), "session", "failing1");
        scanner.open_files = Box::new(process::open_files);
        let recovered = probe_again(&mut scanner, root.path(), "session", "failing1");
        drop(holder);
        assert!(matches!(before, ShellProbe::Running));
        assert!(matches!(failed, ShellProbe::Unknown));
        assert!(matches!(recovered, ShellProbe::Running));
    }

    #[test]
    fn a_probe_that_hangs_is_unknown_until_it_answers() {
        let root = tempfile::tempdir().unwrap();
        plant(root.path(), "hanging1");
        let (release, held) = mpsc::channel::<()>();
        let scanner = Scanner {
            open_files: Box::new(move |pid| {
                let _ = held.recv();
                process::open_files(pid)
            }),
            ..Scanner::default()
        };
        let mut prober = Prober::new(scanner, Duration::from_millis(50));
        let mut probe = || {
            prober
                .tasks_within(
                    root.path().to_path_buf(),
                    "session",
                    &["hanging1".to_string()],
                )
                .pop()
                .unwrap()
        };
        assert!(matches!(probe(), ShellProbe::Unknown));
        assert!(matches!(probe(), ShellProbe::Unknown));
        drop(release);
        assert!(becomes(&ShellProbe::Gone, probe));
    }

    #[test]
    fn a_running_task_does_not_reexamine_settled_processes() {
        let root = tempfile::tempdir().unwrap();
        let path = plant(root.path(), "steady1");
        let first = hold(&path);
        let mut scanner = Scanner::default();
        let before = probe_again(&mut scanner, root.path(), "session", "steady1");
        scanner.open_files = Box::new(|pid| {
            assert_ne!(
                pid,
                std::process::id(),
                "a settled process was examined again"
            );
            process::open_files(pid)
        });
        let second = hold(&path);
        let joined = probe_again(&mut scanner, root.path(), "session", "steady1");
        let holders = scanner.holders_of(&HashSet::from([FileId::of(&path).unwrap()]));
        let expected = [first.0.id(), second.0.id()];
        drop((first, second));
        assert!(matches!(before, ShellProbe::Running));
        assert!(matches!(joined, ShellProbe::Running));
        assert!(expected.iter().all(|pid| holders.contains(pid)));
    }

    #[test]
    fn tasks_are_found_where_claude_code_puts_its_temporary_files() {
        let folder = |macos, set: &[(&str, &str)]| {
            claude_temporary_folder(macos, |name| {
                set.iter()
                    .find(|(known, _)| *known == name)
                    .map(|(_, value)| OsString::from(value))
            })
        };
        let moved = [("TMPDIR", "/system"), ("CLAUDE_CODE_TMPDIR", "/chosen")];
        assert_eq!(folder(true, &[]), Path::new("/tmp"));
        assert_eq!(folder(false, &[]), Path::new("/tmp"));
        assert_eq!(folder(true, &moved), Path::new("/chosen"));
        assert_eq!(folder(false, &moved), Path::new("/chosen"));
        assert_eq!(folder(true, &moved[..1]), Path::new("/tmp"));
        assert_eq!(folder(false, &moved[..1]), Path::new("/system"));
        assert_eq!(folder(false, &[("TMPDIR", "")]), Path::new("/tmp"));
    }
}

use super::{FileId, program_name};
use std::collections::HashSet;
use std::ffi::{CStr, c_int, c_void};
use std::io;
use std::mem::{MaybeUninit, size_of};
use std::ptr;

const PROC_UID_ONLY: u32 = 4;
const PROC_PIDFDVNODEINFO: c_int = 1;
const PROC_PIDFDSOCKETINFO: c_int = 3;
const SOCKINFO_TCP: c_int = 2;
const TSI_S_LISTEN: c_int = 1;
const SPARE_ENTRIES: usize = 32;

#[repr(C)]
struct VnodeDescriptor {
    file: [u64; 3],
    vnode: libc::vnode_info,
}

#[repr(C)]
struct SocketDescriptor {
    file: [u64; 3],
    stat: libc::vinfo_stat,
    before_kind: [u32; 24],
    kind: c_int,
    reserved: u32,
    tcp_addresses: [u32; 20],
    tcp_state: c_int,
    rest: [u32; 111],
}

const _: () = {
    assert!(size_of::<VnodeDescriptor>() == 176);
    assert!(std::mem::offset_of!(VnodeDescriptor, vnode) == 24);
    assert!(size_of::<SocketDescriptor>() == 792);
    assert!(std::mem::offset_of!(SocketDescriptor, kind) == 256);
    assert!(std::mem::offset_of!(SocketDescriptor, tcp_state) == 344);
};

pub(crate) fn inspectable_pids() -> io::Result<HashSet<u32>> {
    let user = unsafe { libc::geteuid() };
    pids(|buffer, size| unsafe { libc::proc_listpids(PROC_UID_ONLY, user, buffer, size) })
}

fn children(pid: u32) -> io::Result<HashSet<u32>> {
    const PROC_PPID_ONLY: u32 = 6;
    pids(|buffer, size| unsafe { libc::proc_listpids(PROC_PPID_ONLY, pid, buffer, size) })
}

fn pids(list: impl Fn(*mut c_void, c_int) -> c_int) -> io::Result<HashSet<u32>> {
    let found: Vec<c_int> = entries(list)?;
    Ok(found
        .into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid != 0)
        .collect())
}

fn entries<T: Copy>(list: impl Fn(*mut c_void, c_int) -> c_int) -> io::Result<Vec<T>> {
    let mut capacity = checked(|| list(ptr::null_mut(), 0))? / size_of::<T>() + SPARE_ENTRIES;
    loop {
        let mut found: Vec<T> = Vec::with_capacity(capacity);
        let size = c_int::try_from(capacity * size_of::<T>()).map_err(io::Error::other)?;
        let count = checked(|| list(found.as_mut_ptr().cast(), size))? / size_of::<T>();
        if count < capacity {
            unsafe { found.set_len(count) };
            return Ok(found);
        }
        capacity *= 2;
    }
}

fn checked(call: impl FnOnce() -> c_int) -> io::Result<usize> {
    unsafe { *libc::__error() = 0 };
    let result = call();
    if result <= 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(0) {
            return Err(error);
        }
    }
    usize::try_from(result).map_err(io::Error::other)
}

fn descriptors(pid: c_int) -> io::Result<Vec<libc::proc_fdinfo>> {
    match entries(|buffer, size| unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, buffer, size)
    }) {
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(Vec::new()),
        found => found,
    }
}

fn describe<T>(pid: c_int, descriptor: c_int, flavor: c_int) -> io::Result<Option<T>> {
    let mut details = MaybeUninit::<T>::uninit();
    let size = size_of::<T>();
    let read = checked(|| unsafe {
        libc::proc_pidfdinfo(
            pid,
            descriptor,
            flavor,
            details.as_mut_ptr().cast(),
            size as c_int,
        )
    });
    match read {
        Ok(read) if read == size => Ok(Some(unsafe { details.assume_init() })),
        Ok(read) => Err(io::Error::other(format!(
            "descriptor details were {read} bytes, not {size}"
        ))),
        Err(error) if error.raw_os_error() == Some(libc::ENOMEM) => Err(error),
        Err(_) => Ok(None),
    }
}

pub(crate) fn open_files(pid: u32) -> io::Result<HashSet<FileId>> {
    let pid = c_int::try_from(pid).map_err(io::Error::other)?;
    let mut files = HashSet::new();
    for descriptor in descriptors(pid)? {
        if descriptor.proc_fdtype == libc::PROX_FDTYPE_VNODE as u32
            && let Some(details) =
                describe::<VnodeDescriptor>(pid, descriptor.proc_fd, PROC_PIDFDVNODEINFO)?
        {
            let stat = details.vnode.vi_stat;
            files.insert(FileId {
                device: i64::from(stat.vst_dev.cast_signed()).cast_unsigned(),
                inode: stat.vst_ino,
            });
        }
    }
    Ok(files)
}

pub(crate) fn tcp_listener(pids: &HashSet<u32>) -> bool {
    pids.iter().any(|pid| listens(*pid).unwrap_or(false))
}

fn listens(pid: u32) -> io::Result<bool> {
    let pid = c_int::try_from(pid).map_err(io::Error::other)?;
    for descriptor in descriptors(pid)? {
        if descriptor.proc_fdtype == libc::PROX_FDTYPE_SOCKET as u32
            && let Ok(Some(details)) =
                describe::<SocketDescriptor>(pid, descriptor.proc_fd, PROC_PIDFDSOCKETINFO)
            && details.kind == SOCKINFO_TCP
            && details.tcp_state == TSI_S_LISTEN
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn descendants(roots: &HashSet<u32>) -> io::Result<HashSet<u32>> {
    let mut found = roots.clone();
    let mut queue: Vec<u32> = roots.iter().copied().collect();
    while let Some(pid) = queue.pop() {
        for child in children(pid)? {
            if found.insert(child) {
                queue.push(child);
            }
        }
    }
    Ok(found)
}

fn summary(pid: u32) -> io::Result<Option<libc::proc_bsdshortinfo>> {
    let pid = c_int::try_from(pid).map_err(io::Error::other)?;
    let mut details = MaybeUninit::<libc::proc_bsdshortinfo>::uninit();
    let size = size_of::<libc::proc_bsdshortinfo>();
    match checked(|| unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDT_SHORTBSDINFO,
            0,
            details.as_mut_ptr().cast(),
            size as c_int,
        )
    }) {
        Ok(read) if read == size => Ok(Some(unsafe { details.assume_init() })),
        Ok(read) => Err(io::Error::other(format!(
            "process details were {read} bytes, not {size}"
        ))),
        Err(error) if error.raw_os_error() == Some(libc::ESRCH) => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn parent(pid: u32) -> io::Result<Option<u32>> {
    Ok(summary(pid)?.map(|details| details.pbsi_ppid))
}

pub(crate) fn program(pid: u32) -> Option<String> {
    first_argument(pid)
        .or_else(|| {
            let details = summary(pid).ok()??;
            let name = unsafe { CStr::from_ptr(details.pbsi_comm.as_ptr()) };
            Some(name.to_string_lossy().into_owned())
        })
        .map(|command| program_name(&command))
}

fn first_argument(pid: u32) -> Option<String> {
    let mut query = [
        libc::CTL_KERN,
        libc::KERN_PROCARGS2,
        c_int::try_from(pid).ok()?,
    ];
    let mut read = |buffer: *mut c_void, size: &mut usize| unsafe {
        libc::sysctl(query.as_mut_ptr(), 3, buffer, size, ptr::null_mut(), 0) == 0
    };
    let mut size = 0;
    if !read(ptr::null_mut(), &mut size) {
        return None;
    }
    let mut arguments = vec![0_u8; size];
    if !read(arguments.as_mut_ptr().cast(), &mut size) {
        return None;
    }
    arguments.truncate(size);
    let after_count = arguments.get(size_of::<c_int>()..)?;
    let path_end = after_count.iter().position(|byte| *byte == 0)?;
    let padded = &after_count[path_end..];
    let start = padded.iter().position(|byte| *byte != 0)?;
    let command = padded[start..].split(|byte| *byte == 0).next()?;
    Some(String::from_utf8_lossy(command).into_owned())
}

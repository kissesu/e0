//! 仅向内核查询本次启动的子进程及其可核对的后代。进程名、工作目录和组号不能证明归属。
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    io,
    mem::{MaybeUninit, size_of, size_of_val},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    ptr,
};

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub(super) struct Instance {
    pub pid: i32,
    pub born_us: u64,
    pub uid: u32,
}

impl Instance {
    pub fn valid(&self) -> bool {
        self.pid > 1 && self.born_us > 0 && self.uid == unsafe { libc::geteuid() }
    }

    pub fn live(self) -> Result<bool> {
        let Some((actual, _)) = inspect(self.pid)? else {
            return Ok(false);
        };
        if actual.born_us != self.born_us {
            return Ok(false);
        }
        ensure!(
            actual.uid == self.uid,
            "原生工具的用户身份已变化，保留登记待核对"
        );
        Ok(true)
    }

    pub fn signal(self, sig: i32) -> Result<()> {
        ensure!(
            self.valid() && self.pid != std::process::id() as i32,
            "进程归属无效"
        );
        // 每次发送前重新核对创建时间。已消失或编号复用时不触及新进程。
        if self.live()? && unsafe { libc::kill(self.pid, sig) } != 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                return Err(error.into());
            }
        }
        Ok(())
    }
}

pub(super) fn inspect(pid: i32) -> Result<Option<(Instance, i32)>> {
    ensure!(pid > 1, "无效的进程号");
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let size = size_of_val(&info) as i32;
    // SAFETY: PROC_PIDTBSDINFO 只写入给出的缓冲区，完整返回后才读取。
    let n = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if n <= 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(libc::ESRCH) {
            return Ok(None);
        }
        return Err(error.into());
    }
    ensure!(n == size, "进程信息不完整");
    let info = unsafe { info.assume_init() };
    if info.pbi_status == libc::SZOMB {
        return Ok(None);
    }
    ensure!(info.pbi_pid == pid as u32, "进程号已变化");
    Ok(Some((
        Instance {
            pid,
            born_us: info.pbi_start_tvsec * 1_000_000 + info.pbi_start_tvusec,
            uid: info.pbi_uid,
        },
        info.pbi_ppid as i32,
    )))
}

pub(super) fn children(parent: Instance) -> Result<Vec<Instance>> {
    if !parent.live()? {
        return Ok(vec![]);
    }
    let mut pids = vec![0i32; 16];
    loop {
        let bytes = i32::try_from(size_of_val(pids.as_slice()))?;
        // SAFETY: 只查询给定已登记父进程的直接子进程。入参长度是字节，返回值是个数。
        let n = unsafe { libc::proc_listchildpids(parent.pid, pids.as_mut_ptr().cast(), bytes) };
        if n < 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ESRCH) {
                return Ok(vec![]);
            }
            return Err(error.into());
        }
        if n < bytes / size_of::<i32>() as i32 {
            pids.truncate(n as usize);
            break;
        }
        pids.resize(pids.len() * 2, 0);
    }
    let mut result = vec![];
    for pid in pids {
        if let Some((key, ppid)) = inspect(pid)?
            && ppid == parent.pid
        {
            ensure!(
                key.valid() && key.born_us >= parent.born_us,
                "工具的用户或创建时间与父进程不符"
            );
            result.push(key);
        }
    }
    // 快照前后父进程必须是同一实例，避免把被复用的父进程号当作归属证据。
    if !result.is_empty() && !parent.live()? {
        result.clear();
    }
    Ok(result)
}

/// 内核只在 fork、退出或客户端主动结束时通知，无空闲轮询。
pub(super) struct Queue(OwnedFd);
impl Queue {
    pub fn new() -> Result<Self> {
        let fd = unsafe { libc::kqueue() };
        if fd < 0 {
            return Err(io::Error::last_os_error().into());
        }
        // SAFETY: 新建描述符仅由此 OwnedFd 持有。
        let queue = Self(unsafe { OwnedFd::from_raw_fd(fd) });
        queue.change(0, libc::EVFILT_USER, libc::EV_ADD | libc::EV_CLEAR, 0)?;
        Ok(queue)
    }
    fn change(&self, ident: usize, filter: i16, flags: u16, fflags: u32) -> io::Result<()> {
        let event = libc::kevent {
            ident,
            filter,
            flags,
            fflags,
            data: 0,
            udata: ptr::null_mut(),
        };
        loop {
            if unsafe {
                libc::kevent(
                    self.0.as_raw_fd(),
                    &event,
                    1,
                    ptr::null_mut(),
                    0,
                    ptr::null(),
                )
            } == 0
            {
                return Ok(());
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err);
            }
        }
    }
    pub fn watch(&self, key: Instance) -> Result<()> {
        if let Err(error) = self.change(
            key.pid as usize,
            libc::EVFILT_PROC,
            libc::EV_ADD | libc::EV_CLEAR,
            libc::NOTE_FORK | libc::NOTE_EXIT,
        ) && error.raw_os_error() != Some(libc::ESRCH)
        {
            return Err(error.into());
        }
        Ok(())
    }
    pub fn stop(&self) -> Result<()> {
        Ok(self.change(0, libc::EVFILT_USER, 0, libc::NOTE_TRIGGER)?)
    }
    pub fn next(&self) -> Result<Option<i32>> {
        loop {
            let mut event = MaybeUninit::<libc::kevent>::uninit();
            let n = unsafe {
                libc::kevent(
                    self.0.as_raw_fd(),
                    ptr::null(),
                    0,
                    event.as_mut_ptr(),
                    1,
                    ptr::null(),
                )
            };
            if n == 1 {
                let event = unsafe { event.assume_init() };
                ensure!(event.flags & libc::EV_ERROR == 0, "原生进程事件无法读取");
                return Ok((event.filter == libc::EVFILT_PROC).then_some(event.ident as i32));
            }
            let err = io::Error::last_os_error();
            if err.kind() != io::ErrorKind::Interrupted {
                return Err(err.into());
            }
        }
    }
}

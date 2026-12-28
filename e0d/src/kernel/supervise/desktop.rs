//! 只查询目标应用主程序的占用者。后台用同一可执行文件承载的 Agent SDK 桥由交接等待。
use super::bundle;
use anyhow::{Result, ensure};
use std::{ffi::CString, mem::MaybeUninit, os::unix::ffi::OsStrExt, path::Path, process::Command};

unsafe extern "C" {
    fn proc_listpidspath(
        ty: u32,
        uid: u32,
        path: *const libc::c_char,
        flags: u32,
        buffer: *mut libc::c_void,
        size: i32,
    ) -> i32;
}

fn runs(pid: i32, executable: &Path) -> bool {
    let mut bytes = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: proc_pidpath 仅向指定容量的缓冲区写入实际可执行文件路径。
    let n = unsafe { libc::proc_pidpath(pid, bytes.as_mut_ptr().cast(), bytes.len() as u32) };
    n > 0 && bytes.split(|b| *b == 0).next() == Some(executable.as_os_str().as_bytes())
}

pub(crate) fn is_desktop(pid: i32) -> bool {
    let Ok(backend) = std::env::current_exe() else {
        return false;
    };
    if let Some(app) = bundle::packaged(&backend) {
        return runs(pid, &app.join("Contents/MacOS/e0 Next")) && !bridge(pid, &backend);
    }
    #[cfg(debug_assertions)]
    if let Ok(electron) = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../desktop/node_modules/electron/dist/Electron.app/Contents/MacOS/Electron")
        .canonicalize()
    {
        return runs(pid, &electron);
    }
    false
}

fn bridge(pid: i32, backend: &Path) -> bool {
    let mut info = MaybeUninit::<libc::proc_bsdinfo>::uninit();
    let len = size_of_val(&info) as i32;
    // SAFETY: 仅在返回完整的进程描述时读取父进程号。
    unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            info.as_mut_ptr().cast(),
            len,
        ) == len
            && runs(info.assume_init().pbi_ppid as i32, backend)
    }
}

pub(super) fn exited(app: &Path) -> Result<()> {
    let info = Command::new("/usr/bin/plutil")
        .args(["-extract", "CFBundleExecutable", "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()?;
    let name = std::str::from_utf8(&info.stdout)?.trim_end();
    ensure!(
        info.status.success() && !name.is_empty() && !name.contains('/'),
        "无法核对桌面主程序"
    );
    let exe = app.join("Contents/MacOS").join(name);
    ensure!(
        exe.symlink_metadata()?.is_file() && exe.canonicalize()? == exe,
        "桌面主程序路径无效"
    );
    check_occupancy(&exe, &bundle::executable(app))
}

fn check_occupancy(exe: &Path, backend: &Path) -> Result<()> {
    let path = CString::new(exe.as_os_str().as_bytes())?;
    // Darwin sys/proc_info.h。只取当前用户、引用这一可执行文件的进程号。
    const PROC_UID_ONLY: u32 = 4;
    let mut pids = vec![0i32; 32];
    loop {
        let size = i32::try_from(size_of_val(pids.as_slice()))?;
        // SAFETY: 路径以零结尾，数组与以字节计的容量一致，调用期间均有效。
        let n = unsafe {
            proc_listpidspath(
                PROC_UID_ONLY,
                libc::geteuid(),
                path.as_ptr(),
                0,
                pids.as_mut_ptr().cast(),
                size,
            )
        };
        ensure!(
            n >= 0 && n <= size && n % 4 == 0,
            "无法核对桌面程序是否已退出"
        );
        if n == size {
            pids.resize(pids.len() * 2, 0);
            continue;
        }
        for &pid in &pids[..n as usize / size_of::<i32>()] {
            ensure!(
                !runs(pid, exe) || bridge(pid, backend),
                "请先退出 e0 Next，再进行换版。关闭窗口后应用仍可能在运行。"
            );
        }
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn exact_desktop_program_not_a_same_named_copy() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path().canonicalize()?;
        // 直接核实测试进程本身。另一个目录仅创建同名普通文件，绝不运行临时应用。
        let occupied = std::env::current_exe()?.canonicalize()?;
        let sibling = root.join(occupied.file_name().unwrap());
        fs::write(&sibling, b"")?;
        let backend = root.join("e0d");
        let here = check_occupancy(&occupied, &backend);
        ensure!(
            here.is_err_and(|e| e.to_string().contains("退出 e0 Next")),
            "未识别正在运行的本进程"
        );
        check_occupancy(&sibling, &backend)
    }
}

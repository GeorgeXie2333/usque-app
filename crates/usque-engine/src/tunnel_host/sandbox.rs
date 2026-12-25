use super::component::Image;
#[cfg(unix)]
use std::io;
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncWrite};
pub struct Process {
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    #[cfg(unix)]
    _child: tokio::process::Child,
    pub output: Pin<Box<dyn AsyncRead + Send>>,
    pub input: Pin<Box<dyn AsyncWrite + Send>>,
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{remove_container, spawn};

#[cfg(unix)]
pub fn spawn(image: &Image) -> io::Result<Process> {
    use std::process::Stdio;
    use tokio::process::Command;
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut cmd = Command::new("/usr/bin/sandbox-exec");
        cmd.args([
            "-p",
            "(version 1)(allow default)(deny network*)(deny file-write*)(deny process-fork)",
        ])
        .arg(&image.path);
        cmd
    };
    #[cfg(target_os = "linux")]
    let mut cmd = {
        let mut cmd = Command::new(&image.path);
        // SAFETY: only async-signal-safe syscalls and stack allocations after fork.
        unsafe {
            cmd.pre_exec(no_sockets);
        }
        cmd
    };
    let mut child = cmd
        .env_clear()
        .current_dir("/")
        .kill_on_drop(true)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let input = Box::pin(child.stdin.take().ok_or(io::ErrorKind::BrokenPipe)?);
    let output = Box::pin(child.stdout.take().ok_or(io::ErrorKind::BrokenPipe)?);
    Ok(Process {
        _child: child,
        input,
        output,
    })
}

// This ships only for native Linux x86_64 and aarch64. Refuse alternate
// syscall tables, x32 and io_uring in addition to direct network syscalls.
#[cfg(target_os = "linux")]
fn no_sockets() -> io::Result<()> {
    let arch = if cfg!(target_arch = "x86_64") {
        0xc000003e
    } else {
        0xc00000b7
    };
    let stmt = |code, k| libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    };
    let jump = |code, k, jt, jf| libc::sock_filter { code, jt, jf, k };
    let kill = stmt(6, libc::SECCOMP_RET_KILL_PROCESS);
    let deny = stmt(6, libc::SECCOMP_RET_ERRNO | libc::EPERM as u32);
    let mut filter = [
        stmt(0x20, 4),
        jump(0x15, arch, 1, 0),
        kill,
        stmt(0x20, 0),
        jump(0x35, 0x40000000, 0, 1),
        deny,
        jump(0x15, libc::SYS_socket as u32, 0, 1),
        deny,
        jump(0x15, libc::SYS_connect as u32, 0, 1),
        deny,
        jump(0x15, libc::SYS_io_uring_setup as u32, 0, 1),
        deny,
        jump(0x15, libc::SYS_ptrace as u32, 0, 1),
        deny,
        jump(0x15, libc::SYS_pidfd_getfd as u32, 0, 1),
        deny,
        stmt(6, libc::SECCOMP_RET_ALLOW),
    ];
    let program = libc::sock_fprog {
        len: filter.len() as _,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: filter and program are live and kernel copies them before return.
    unsafe {
        if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) != 0
            || libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0
            || libc::prctl(libc::PR_SET_SECCOMP, libc::SECCOMP_MODE_FILTER, &program) != 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

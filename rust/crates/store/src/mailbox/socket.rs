//! Wake a listening agent through its same-user Unix socket.
use super::invalid;
use std::{
    io,
    os::unix::{io::AsRawFd, net::UnixStream},
};

/// Verify the connected process, independent of the socket file's owner.
pub fn same_user(conn: &UnixStream) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of_val(&cred) as libc::socklen_t;
        // SAFETY: the socket is borrowed and cred is the indicated size.
        unsafe {
            if libc::getsockopt(
                conn.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            ) != 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(cred.uid == libc::getuid())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both output pointers are valid and the stream owns the fd.
        unsafe {
            Ok(
                libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) == 0
                    && uid == libc::getuid(),
            )
        }
    }
}

/// The socket address for a `unix:` wake address.
fn socket_address(address: &str) -> io::Result<(libc::sockaddr_un, libc::socklen_t)> {
    let path = address
        .strip_prefix("unix:")
        .ok_or_else(|| invalid("invalid address"))?;
    // SAFETY: sockaddr_un is a plain C struct. Reserve the final NUL.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if path.len() >= addr.sun_path.len() || path.contains('\0') {
        return Err(invalid("invalid socket path"));
    }
    addr.sun_family = libc::AF_UNIX as _;
    for (dst, b) in addr.sun_path.iter_mut().zip(path.bytes()) {
        *dst = b as _;
    }
    let len = std::mem::size_of_val(&addr) as libc::socklen_t;
    #[cfg(target_os = "macos")]
    {
        addr.sun_len = len as u8;
    }
    Ok((addr, len))
}

pub fn wake(address: &str) -> io::Result<()> {
    use std::os::fd::FromRawFd;
    let (addr, len) = socket_address(address)?;
    // SAFETY: transfer the new fd exactly once, and borrow the initialized
    // address and poll descriptor only for the duration of each call.
    let client = unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        let stream = UnixStream::from_raw_fd(fd);
        stream.set_nonblocking(true)?;
        if libc::connect(fd, (&addr as *const libc::sockaddr_un).cast(), len) != 0 {
            let e = io::Error::last_os_error();
            if e.raw_os_error() != Some(libc::EINPROGRESS) {
                return Err(e);
            }
            let mut poll = libc::pollfd {
                fd,
                events: libc::POLLOUT,
                revents: 0,
            };
            match libc::poll(&mut poll, 1, 1000) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Err(io::ErrorKind::TimedOut.into()),
                _ => {
                    if let Some(e) = stream.take_error()? {
                        return Err(e);
                    }
                }
            }
        }
        stream
    };
    if !same_user(&client)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "wrong socket owner",
        ));
    }
    Ok(())
}

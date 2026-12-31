//! Wake a listening agent through its same-user Unix socket.
use super::invalid;
use rustix::{
    event::{poll, PollFd, PollFlags, Timespec},
    io::Errno,
    net::{self, AddressFamily, SocketAddrUnix, SocketType},
};
use std::{io, os::unix::net::UnixStream};

/// Verify the connected process, independent of the socket file's owner.
pub fn same_user(conn: &UnixStream) -> io::Result<bool> {
    #[cfg(target_os = "linux")]
    {
        let cred = net::sockopt::socket_peercred(conn)?;
        Ok(cred.uid == rustix::process::getuid())
    }
    #[cfg(not(target_os = "linux"))]
    {
        use std::os::unix::io::AsRawFd;
        let (mut uid, mut gid) = (0, 0);
        // SAFETY: both output pointers are valid and the stream owns the fd.
        // rustix has no getpeereid.
        let found = unsafe { libc::getpeereid(conn.as_raw_fd(), &mut uid, &mut gid) == 0 };
        Ok(found && uid == rustix::process::getuid().as_raw())
    }
}

/// The socket address for a `unix:` wake address. std's check reserves
/// the final NUL and refuses an inner one.
fn socket_address(address: &str) -> io::Result<SocketAddrUnix> {
    let path = address
        .strip_prefix("unix:")
        .ok_or_else(|| invalid("invalid address"))?;
    std::os::unix::net::SocketAddr::from_pathname(path)
        .map_err(|_| invalid("invalid socket path"))?;
    Ok(SocketAddrUnix::new(path)?)
}

/// A nonblocking connect that waits up to a second for the listener.
fn connect(addr: &SocketAddrUnix) -> io::Result<UnixStream> {
    let stream = UnixStream::from(net::socket(AddressFamily::UNIX, SocketType::STREAM, None)?);
    stream.set_nonblocking(true)?;
    match net::connect(&stream, addr) {
        Ok(()) => return Ok(stream),
        Err(Errno::INPROGRESS) => {}
        Err(e) => return Err(e.into()),
    }
    let mut fds = [PollFd::new(&stream, PollFlags::OUT)];
    let second = Timespec {
        tv_sec: 1,
        tv_nsec: 0,
    };
    if poll(&mut fds, Some(&second))? == 0 {
        return Err(io::ErrorKind::TimedOut.into());
    }
    match stream.take_error()? {
        Some(e) => Err(e),
        None => Ok(stream),
    }
}

pub fn wake(address: &str) -> io::Result<()> {
    let client = connect(&socket_address(address)?)?;
    if !same_user(&client)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "wrong socket owner",
        ));
    }
    Ok(())
}

use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::time::Duration;

use crate::udp::EHOSTDOWN;

/// Bidirectional connection to the client (TCP or a usbmuxd socket).
pub trait Conn: Read + Write + Send {
    fn try_clone_conn(&self) -> io::Result<Box<dyn Conn>>;
    fn shutdown_conn(&self);
    fn set_read_timeout_conn(&self, d: Option<Duration>) -> io::Result<()>;
    fn tune(&self) {}
    /// Sends a whole message (the encrypted link's frames go through here).
    fn send_all(&mut self, b: &[u8]) -> io::Result<()> {
        self.write_all(b)
    }
    /// The remote address for network connections (None for usbmuxd).
    fn peer_addr_conn(&self) -> Option<std::net::SocketAddr> {
        None
    }
}

impl Conn for TcpStream {
    fn try_clone_conn(&self) -> io::Result<Box<dyn Conn>> {
        Ok(Box::new(self.try_clone()?))
    }
    fn shutdown_conn(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
    fn set_read_timeout_conn(&self, d: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(d)
    }
    fn tune(&self) {
        let _ = self.set_nodelay(true);
    }
    #[cfg(target_os = "macos")]
    fn send_all(&mut self, b: &[u8]) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        let fd = self.as_raw_fd();
        let mut s = &*self;
        write_kept(b, || mac::send_room(fd), |chunk| s.write(chunk), || mac::wait_writable(fd))
    }
    fn peer_addr_conn(&self) -> Option<std::net::SocketAddr> {
        self.peer_addr().ok()
    }
}

/// The most one write takes: well inside the send buffer, so the kernel queues it in one go.
const CHUNK: usize = 64 * 1024;

/// Writes all of `buf`. macOS's TCP queues a write's bytes and only then may report "host down" (the
/// iPad's Wi-Fi gone for a moment, ARP failing): the connection lives on and sends them once the iPad is
/// back, so writing them again would send them twice, and ending the session ended a session that was
/// fine (2026-12-20 04:56). So a write never takes more than the buffer has room for (`room`: free
/// bytes now; None where the system cannot say), and one that reports host down counts as written.
/// `wait`: until there is room.
fn write_kept(
    mut buf: &[u8],
    mut room: impl FnMut() -> Option<usize>,
    mut write: impl FnMut(&[u8]) -> io::Result<usize>,
    mut wait: impl FnMut() -> io::Result<()>,
) -> io::Result<()> {
    while !buf.is_empty() {
        let Some(free) = room() else {
            // nothing known about the buffer: a failed write may have queued any part of it
            return loop {
                match write(buf) {
                    Ok(0) => break Err(io::ErrorKind::WriteZero.into()),
                    Ok(n) => {
                        buf = &buf[n..];
                        if buf.is_empty() {
                            break Ok(());
                        }
                    }
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(e) => break Err(e),
                }
            };
        };
        if free == 0 {
            wait()?;
            continue;
        }
        let chunk = &buf[..buf.len().min(free).min(CHUNK)];
        match write(chunk) {
            Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(n) => buf = &buf[n..],
            Err(e) if e.raw_os_error() == Some(EHOSTDOWN) => {
                eprintln!("{} TCP: the iPad's network is down for a moment; its bytes are queued, going on", crate::session::wall_clock());
                buf = &buf[chunk.len()..];
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::io;
    use std::os::raw::{c_int, c_void};

    #[repr(C)]
    struct PollFd {
        fd: c_int,
        events: i16,
        revents: i16,
    }
    extern "C" {
        fn getsockopt(fd: c_int, level: c_int, name: c_int, value: *mut c_void, len: *mut u32) -> c_int;
        fn poll(fds: *mut PollFd, n: u32, timeout_ms: c_int) -> c_int;
    }
    const SOL_SOCKET: c_int = 0xffff;
    const SO_SNDBUF: c_int = 0x1001;
    const SO_NWRITE: c_int = 0x1024; // bytes in the send buffer, not yet acknowledged
    const POLLOUT: i16 = 0x0004;
    const POLLERR: i16 = 0x0008;
    const POLLHUP: i16 = 0x0010;
    const POLLNVAL: i16 = 0x0020;

    fn opt(fd: c_int, name: c_int) -> Option<usize> {
        let mut v: c_int = 0;
        let mut len = std::mem::size_of::<c_int>() as u32;
        let rc = unsafe { getsockopt(fd, SOL_SOCKET, name, &mut v as *mut c_int as *mut c_void, &mut len) };
        (rc == 0 && v >= 0).then_some(v as usize)
    }

    /// Free bytes in the socket's send buffer.
    pub fn send_room(fd: c_int) -> Option<usize> {
        Some(opt(fd, SO_SNDBUF)?.saturating_sub(opt(fd, SO_NWRITE)?))
    }

    /// Until the socket takes more (checked again every second); a closed one is an error.
    pub fn wait_writable(fd: c_int) -> io::Result<()> {
        let mut p = PollFd { fd, events: POLLOUT, revents: 0 };
        let rc = unsafe { poll(&mut p, 1, 1000) };
        if rc < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted { Ok(()) } else { Err(e) };
        }
        if p.revents & (POLLERR | POLLHUP | POLLNVAL) != 0 {
            return Err(io::ErrorKind::BrokenPipe.into());
        }
        Ok(())
    }
}

#[cfg(unix)]
impl Conn for std::os::unix::net::UnixStream {
    fn try_clone_conn(&self) -> io::Result<Box<dyn Conn>> {
        Ok(Box::new(self.try_clone()?))
    }
    fn shutdown_conn(&self) {
        let _ = self.shutdown(Shutdown::Both);
    }
    fn set_read_timeout_conn(&self, d: Option<Duration>) -> io::Result<()> {
        self.set_read_timeout(d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_down() -> io::Error {
        io::Error::from_raw_os_error(EHOSTDOWN)
    }

    /// A fake socket: `room` bytes of buffer space per call, a script of write results (None: take all).
    struct Fake {
        rooms: Vec<Option<usize>>,
        results: Vec<Option<io::Error>>,
        sent: Vec<u8>,
        writes: Vec<usize>,
        waits: usize,
    }

    impl Fake {
        fn run(&mut self, buf: &[u8]) -> io::Result<()> {
            let mut rooms = std::mem::take(&mut self.rooms).into_iter();
            let mut results = std::mem::take(&mut self.results).into_iter();
            let (sent, writes, waits) = (&mut self.sent, &mut self.writes, &mut self.waits);
            write_kept(
                buf,
                || rooms.next().unwrap_or(Some(1 << 20)),
                |b| {
                    writes.push(b.len());
                    sent.extend_from_slice(b); // the kernel queues them, also when it then reports host down
                    match results.next().flatten() {
                        Some(e) => Err(e),
                        None => Ok(b.len()),
                    }
                },
                || {
                    *waits += 1;
                    Ok(())
                },
            )
        }
    }

    fn fake(rooms: Vec<Option<usize>>, results: Vec<Option<io::Error>>) -> Fake {
        Fake { rooms, results, sent: Vec::new(), writes: Vec::new(), waits: 0 }
    }

    #[test]
    fn host_down_after_queueing_is_not_sent_twice() {
        let msg: Vec<u8> = (0..100u8).collect();
        let mut f = fake(vec![Some(40), Some(40), Some(40)], vec![None, Some(host_down()), None]);
        f.run(&msg).unwrap();
        assert_eq!(f.sent, msg, "every byte once, in order: the session goes on");
        assert_eq!(f.writes, vec![40, 40, 20]);
    }

    #[test]
    fn a_write_never_takes_more_than_the_buffer_has_room_for() {
        let msg = vec![7u8; 50];
        let mut f = fake(vec![Some(0), Some(0), Some(30), Some(64)], vec![]);
        f.run(&msg).unwrap();
        assert_eq!(f.waits, 2, "no room: wait for it");
        assert_eq!(f.writes, vec![30, 20]);
        assert_eq!(f.sent, msg);
    }

    #[test]
    fn other_errors_end_the_write_and_interruptions_are_retried() {
        let mut f = fake(vec![], vec![Some(io::Error::from(io::ErrorKind::Interrupted)), Some(io::Error::from(io::ErrorKind::BrokenPipe))]);
        assert_eq!(f.run(&[1, 2, 3]).unwrap_err().kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(f.writes.len(), 2);
    }

    #[test]
    fn without_a_known_room_host_down_still_ends_it() {
        // (a system that cannot say how much the buffer holds: a failed write may have queued anything)
        let mut f = fake(vec![None], vec![Some(host_down())]);
        assert!(f.run(&[1, 2, 3]).is_err());
    }
}

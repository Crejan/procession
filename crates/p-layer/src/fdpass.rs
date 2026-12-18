//! A file descriptor passed with the first bytes of a connection on the view socket (S1 A).
//!
//! An SSH channel carries bytes only: nothing sent to a forwarded TCP port can arrive as ancillary data at the far
//! end, whatever relay is used. So a connection whose first message came with a descriptor (`SCM_RIGHTS`) was made by
//! a program on this host, as the user the kernel names; a change is accepted on such a connection only. The CLI
//! sends one with its request; the daemon reads the first bytes of every connection with `recvmsg`, closes what came
//! with them at once, and keeps only the fact that one did.
//!
//! What this does not hold against: a relay that the user writes and runs on this host to speak the handshake.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::net::UnixStream as StdStream;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, Interest, ReadBuf};
use tokio::net::UnixStream;

/// The most bytes the first read takes. A request longer than this has the rest read by hyper as usual.
pub const FIRST_READ_BYTES: usize = 8192;

/// The descriptors one message may carry that the daemon looks at; a message with more has the rest dropped by the
/// kernel, which is no change to what it means.
const MAX_FDS: usize = 4;

/// The room for the ancillary data of [`MAX_FDS`] descriptors, aligned as `cmsghdr` wants.
#[repr(C)]
struct Control {
    #[allow(dead_code, reason = "alignment of the buffer")]
    align: [libc::cmsghdr; 0],
    bytes: [u8; 64],
}

const _: () = assert!(std::mem::size_of::<RawFd>() * MAX_FDS + 16 <= 64);

/// Writes `bytes` to `stream` in one message with `fd` attached.
///
/// # Errors
/// What `sendmsg` returned; nothing was sent then, or the message was cut (the caller counts that as sent).
pub fn send_with_fd(stream: &StdStream, bytes: &[u8], fd: RawFd) -> io::Result<usize> {
    let mut control = Control { align: [], bytes: [0; 64] };
    let mut iov = libc::iovec { iov_base: bytes.as_ptr().cast_mut().cast(), iov_len: bytes.len() };
    // SAFETY: `msghdr` is plain data, zero is a valid empty value; every pointer set below names a buffer that lives
    // until `sendmsg` returns, and the control buffer is large enough for one descriptor (asserted above).
    let sent = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &raw mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.bytes.as_mut_ptr().cast();
        msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as _;
        let cmsg = libc::CMSG_FIRSTHDR(&raw const msg);
        (*cmsg).cmsg_level = libc::SOL_SOCKET;
        (*cmsg).cmsg_type = libc::SCM_RIGHTS;
        (*cmsg).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::copy_nonoverlapping(
            (&raw const fd).cast::<u8>(),
            libc::CMSG_DATA(cmsg),
            std::mem::size_of::<RawFd>(),
        );
        libc::sendmsg(stream.as_raw_fd(), &raw const msg, libc::MSG_NOSIGNAL)
    };
    usize::try_from(sent).map_err(|_| io::Error::last_os_error())
}

/// `recvmsg`'s flag that makes the received descriptors close-on-exec. macOS has none: there they are closed at once
/// here, with nothing in between that starts a child.
#[cfg(target_os = "linux")]
const RECV_FLAGS: libc::c_int = libc::MSG_CMSG_CLOEXEC;
#[cfg(not(target_os = "linux"))]
const RECV_FLAGS: libc::c_int = 0;

/// One `recvmsg` into `buf`: how many bytes came, and whether a descriptor came with them. Descriptors are closed
/// here.
fn receive(stream: &UnixStream, buf: &mut [u8]) -> io::Result<(usize, bool)> {
    let mut control = Control { align: [], bytes: [0; 64] };
    let mut iov = libc::iovec { iov_base: buf.as_mut_ptr().cast(), iov_len: buf.len() };
    let mut passed = false;
    // SAFETY: as in `send_with_fd`; the descriptors the kernel installed are taken into `OwnedFd` at once, so each is
    // closed exactly once, and `RECV_FLAGS` keeps them from any child in between where the system has such a flag.
    let got = unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &raw mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = control.bytes.as_mut_ptr().cast();
        msg.msg_controllen = control.bytes.len() as _;
        let got = libc::recvmsg(stream.as_raw_fd(), &raw mut msg, RECV_FLAGS);
        if got >= 0 {
            let mut cmsg = libc::CMSG_FIRSTHDR(&raw const msg);
            while !cmsg.is_null() {
                if (*cmsg).cmsg_level == libc::SOL_SOCKET && (*cmsg).cmsg_type == libc::SCM_RIGHTS {
                    let data = (*cmsg).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                    for i in 0..data / std::mem::size_of::<RawFd>() {
                        let fd = std::ptr::read_unaligned(libc::CMSG_DATA(cmsg).cast::<RawFd>().add(i));
                        drop(OwnedFd::from_raw_fd(fd));
                        passed = true;
                    }
                }
                cmsg = libc::CMSG_NXTHDR(&raw const msg, cmsg);
            }
        }
        got
    };
    usize::try_from(got).map(|n| (n, passed)).map_err(|_| io::Error::last_os_error())
}

/// The first bytes of `stream` and whether a descriptor came with them. The bytes are the start of the connection's
/// request and are given back to the server with [`Prefixed`]. Zero bytes is a peer that closed.
///
/// # Errors
/// The read's error.
pub async fn read_first(stream: &UnixStream) -> io::Result<(Vec<u8>, bool)> {
    let mut buf = vec![0u8; FIRST_READ_BYTES];
    let (n, passed) = stream.async_io(Interest::READABLE, || receive(stream, &mut buf)).await?;
    buf.truncate(n);
    Ok((buf, passed))
}

/// A stream with bytes already read from it put back in front.
pub struct Prefixed<IO> {
    head: Vec<u8>,
    at: usize,
    io: IO,
}

impl<IO> Prefixed<IO> {
    /// `io`, preceded by `head`.
    pub fn new(head: Vec<u8>, io: IO) -> Self {
        Self { head, at: 0, io }
    }
}

impl<IO: AsyncRead + Unpin> AsyncRead for Prefixed<IO> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if this.at < this.head.len() {
            let n = (this.head.len() - this.at).min(buf.remaining());
            buf.put_slice(&this.head[this.at..this.at + n]);
            this.at += n;
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut this.io).poll_read(cx, buf)
    }
}

impl<IO: AsyncWrite + Unpin> AsyncWrite for Prefixed<IO> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}

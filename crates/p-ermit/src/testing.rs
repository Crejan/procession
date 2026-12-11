//! The hang guard of this crate's tests and of its test helpers ([`crate::pty`]), and what a test holds so that nobody
//! else gets it: a port for a program to bind ([`HeldPort`]), a port ([`RefusingPort`]) and a Unix socket file
//! ([`dead_socket`]) where nothing takes a connection.
//!
//! A port or a name that a test finds by taking and letting go is anybody's from then on: another test, another program,
//! or a child that a neighbouring thread is just starting and that still holds a copy of the descriptor.

use std::time::Duration;

/// The ceiling of a wait for an event. It only turns a wait that would never end into a failure that names what was
/// waited for: no test passes or fails by how long it is.
pub const HANG_GUARD: Duration = Duration::from_secs(120);

#[cfg(unix)]
pub use held::{HeldPort, RefusingPort, dead_socket};

#[cfg(unix)]
mod held {
    use std::io;
    use std::net::{TcpListener, TcpStream};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    /// A TCP port for a program that binds the number itself, and the test's for as long as this lives: a socket bound
    /// to it on every address, with `SO_REUSEADDR`, that never listens. The system gives such a port to no bind to port
    /// 0 and to no connection as its own, and a program that sets `SO_REUSEADDR` too (`std`, `tokio`, `sshd`) binds
    /// `127.0.0.1` at that number and listens all the same.
    ///
    /// Connect only once the program says that it listens: before that Linux refuses a connection and macOS, by its
    /// source, leaves it unanswered.
    pub struct HeldPort {
        _socket: TcpStream,
        port: u16,
    }

    impl HeldPort {
        /// # Errors
        /// No TCP port can be bound here.
        pub fn new() -> io::Result<HeldPort> {
            let socket = socket(libc::AF_INET)?;
            let on: libc::c_int = 1;
            // SAFETY: the option's value is a `c_int` that lives through the call, and its length is said.
            done(unsafe {
                libc::setsockopt(
                    socket.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_REUSEADDR,
                    (&raw const on).cast(),
                    length_of(&on),
                )
            })?;
            bind(&socket, &ipv4([0, 0, 0, 0], 0))?;
            // A `TcpStream` only for `local_addr`: it is never connected.
            let socket = TcpStream::from(socket);
            let port = socket.local_addr()?.port();
            Ok(HeldPort { _socket: socket, port })
        }

        #[must_use]
        pub fn port(&self) -> u16 {
            self.port
        }
    }

    /// A TCP port of 127.0.0.1 that refuses every connection for as long as this lives: the near end of a connection to
    /// a listener of its own, **bound before it connects**. An end that `connect` alone bound is not enough: the system
    /// may give its number to a later connection as that one's own port, and a connection to it then connects to itself
    /// and succeeds (17 of 200000 tries on Linux).
    pub struct RefusingPort {
        _listener: TcpListener,
        near: TcpStream,
    }

    impl RefusingPort {
        /// # Errors
        /// No TCP port can be bound here.
        pub fn new() -> io::Result<RefusingPort> {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let near = socket(libc::AF_INET)?;
            bind(&near, &ipv4([127, 0, 0, 1], 0))?;
            let to = ipv4([127, 0, 0, 1], listener.local_addr()?.port());
            // SAFETY: the address is a whole `sockaddr_in` and its length is said.
            done(unsafe { libc::connect(near.as_raw_fd(), (&raw const to).cast(), length_of(&to)) })?;
            Ok(RefusingPort { _listener: listener, near: TcpStream::from(near) })
        }

        /// # Panics
        /// The socket has no address, which a bound one has.
        #[must_use]
        pub fn port(&self) -> u16 {
            self.near.local_addr().expect("a bound socket has an address").port()
        }
    }

    /// Makes a Unix socket file at `path` that refuses every connection: bound and never listening. A listener that was
    /// bound and dropped is not this: a child that another thread starts in that moment holds a copy of it until it runs
    /// its program, and for that long the socket takes connections. A socket that never listened refuses whoever holds
    /// a copy.
    ///
    /// # Errors
    /// The path is too long for a socket, is taken, or no Unix socket can be bound here.
    pub fn dead_socket(path: &Path) -> io::Result<()> {
        let bytes = path.as_os_str().as_bytes();
        // SAFETY: plain data for which all-zero is valid.
        let mut address: libc::sockaddr_un = unsafe { std::mem::zeroed() };
        if bytes.len() >= address.sun_path.len() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "the path is too long for a socket"));
        }
        address.sun_family = libc::AF_UNIX as libc::sa_family_t;
        for (to, from) in address.sun_path.iter_mut().zip(bytes) {
            *to = *from as libc::c_char;
        }
        bind(&socket(libc::AF_UNIX)?, &address)
    }

    /// A stream socket that no program this process starts keeps.
    fn socket(family: libc::c_int) -> io::Result<OwnedFd> {
        // SAFETY: `socket` has no preconditions.
        let fd = unsafe { libc::socket(family, libc::SOCK_STREAM, 0) };
        done(fd)?;
        // SAFETY: a descriptor that was just made and has no other owner.
        let socket = unsafe { OwnedFd::from_raw_fd(fd) };
        // SAFETY: a plain call on a descriptor of our own.
        done(unsafe { libc::fcntl(socket.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC) })?;
        Ok(socket)
    }

    fn ipv4(address: [u8; 4], port: u16) -> libc::sockaddr_in {
        // SAFETY: plain data for which all-zero is valid.
        let mut to: libc::sockaddr_in = unsafe { std::mem::zeroed() };
        to.sin_family = libc::AF_INET as libc::sa_family_t;
        to.sin_port = port.to_be();
        to.sin_addr.s_addr = u32::from_ne_bytes(address);
        to
    }

    /// `address` is a `sockaddr_in` or a `sockaddr_un`.
    fn bind<A>(socket: &OwnedFd, address: &A) -> io::Result<()> {
        // SAFETY: the address is a whole structure of the socket's family and its length is said.
        done(unsafe { libc::bind(socket.as_raw_fd(), std::ptr::from_ref(address).cast(), length_of(address)) })
    }

    fn length_of<T>(_: &T) -> libc::socklen_t {
        libc::socklen_t::try_from(std::mem::size_of::<T>()).expect("a socket structure is small")
    }

    fn done(result: libc::c_int) -> io::Result<()> {
        if result < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::os::unix::net::UnixStream;

        #[test]
        fn a_held_port_is_the_programs_to_bind_and_the_refusing_port_and_the_dead_socket_refuse() {
            let Ok(held) = HeldPort::new() else {
                eprintln!("SKIPPED: this environment does not allow binding a TCP port");
                return;
            };
            // The program: it binds the very number and is reached there.
            let program = TcpListener::bind(("127.0.0.1", held.port())).expect("a held port can be bound");
            let _client = TcpStream::connect(("127.0.0.1", held.port())).expect("and is served");
            program.accept().expect("by the program");
            let refusing = RefusingPort::new().expect("a port");
            let said = TcpStream::connect(("127.0.0.1", refusing.port())).expect_err("nothing listens");
            assert_eq!(said.kind(), io::ErrorKind::ConnectionRefused, "{said}");
            let dir = tempfile::Builder::new().prefix("pe").tempdir_in("/tmp").expect("a short directory");
            let dead = dir.path().join("s");
            dead_socket(&dead).expect("bound");
            let said = UnixStream::connect(&dead);
            let said = said.expect_err("nothing listens");
            assert_eq!(said.kind(), io::ErrorKind::ConnectionRefused, "{said}");
        }
    }
}

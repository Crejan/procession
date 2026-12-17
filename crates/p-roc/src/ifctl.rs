//! The interface knobs: ring size and rx coalescing through the ethtool ioctl (`SIOCETHTOOL`), the
//! admin state (`IFF_UP`) through `SIOCGIFFLAGS` and `SIOCSIFFLAGS`, and the interface index through
//! `SIOCGIFINDEX`. All of the crate's unsafe code for them is here; the two ethtool structs are
//! defined by hand (`repr(C)`, the kernel's fixed UAPI of `linux/ethtool.h`). A write is a
//! read-modify-write of the whole struct, so the fields the caller does not change keep the value the
//! read returned.
//!
//! Reads need no privilege; the writes need `CAP_NET_ADMIN`, and the kernel's answer (`EPERM`,
//! `EOPNOTSUPP`, `ENOMEM`, ...) is the error as it came. An interface that does not exist (`ENODEV`)
//! is `NotFound`, which [`crate::sys::is_gone`] holds for. Elsewhere than Linux every function is
//! `Unsupported`.

use std::io;

/// The kernel's `ETHTOOL_GRINGPARAM`.
pub const ETHTOOL_GRINGPARAM: u32 = 0x10;
/// The kernel's `ETHTOOL_SRINGPARAM`.
pub const ETHTOOL_SRINGPARAM: u32 = 0x11;
/// The kernel's `ETHTOOL_GCOALESCE`.
pub const ETHTOOL_GCOALESCE: u32 = 0x0e;
/// The kernel's `ETHTOOL_SCOALESCE`.
pub const ETHTOOL_SCOALESCE: u32 = 0x0f;

/// `struct ethtool_ringparam`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingParam {
    /// The command.
    pub cmd: u32,
    /// Largest rx ring.
    pub rx_max_pending: u32,
    /// Largest rx mini ring.
    pub rx_mini_max_pending: u32,
    /// Largest rx jumbo ring.
    pub rx_jumbo_max_pending: u32,
    /// Largest tx ring.
    pub tx_max_pending: u32,
    /// Current rx ring.
    pub rx_pending: u32,
    /// Current rx mini ring.
    pub rx_mini_pending: u32,
    /// Current rx jumbo ring.
    pub rx_jumbo_pending: u32,
    /// Current tx ring.
    pub tx_pending: u32,
}

/// `struct ethtool_coalesce`: 23 `u32`. The fields after `rx_coalesce_usecs` are carried as they
/// were read and written back unchanged (`rx_max_coalesced_frames`, the `_irq`, tx, adaptive, rate
/// and `_low`/`_high` fields, `rate_sample_interval`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Coalesce {
    /// The command.
    pub cmd: u32,
    /// `rx_coalesce_usecs`.
    pub rx_coalesce_usecs: u32,
    /// The other 21 fields.
    pub others: [u32; 21],
}

#[cfg(target_os = "linux")]
mod imp {
    use std::io;
    use std::mem::{size_of, zeroed};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

    use super::{Coalesce, ETHTOOL_GCOALESCE, ETHTOOL_GRINGPARAM, ETHTOOL_SCOALESCE, ETHTOOL_SRINGPARAM, RingParam};

    /// The kernel's `IFNAMSIZ` is 16 with the terminating NUL.
    fn request(name: &str) -> io::Result<libc::ifreq> {
        let bytes = name.as_bytes();
        if bytes.is_empty() || bytes.len() >= libc::IFNAMSIZ || bytes.contains(&0) {
            return Err(io::Error::from_raw_os_error(libc::ENODEV));
        }
        // SAFETY: `ifreq` is plain data; all-zero is a valid value of it.
        let mut ifr: libc::ifreq = unsafe { zeroed() };
        for (dst, src) in ifr.ifr_name.iter_mut().zip(bytes) {
            *dst = libc::c_char::from_ne_bytes([*src]);
        }
        Ok(ifr)
    }

    fn socket() -> io::Result<OwnedFd> {
        // SAFETY: socket takes only integers.
        let fd = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `fd` is a descriptor just returned by socket and owned by nobody else.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    /// A missing interface is `NotFound`; any other errno stays as the kernel gave it.
    fn failed() -> io::Error {
        let e = io::Error::last_os_error();
        if e.raw_os_error() == Some(libc::ENODEV) { io::ErrorKind::NotFound.into() } else { e }
    }

    fn ioctl(fd: &OwnedFd, request_code: libc::c_ulong, ifr: &mut libc::ifreq) -> io::Result<()> {
        // SAFETY: `ifr` is a live, initialised `ifreq`, the argument every request used here takes;
        // the kernel reads and writes at most its size.
        let r = unsafe { libc::ioctl(fd.as_raw_fd(), request_code as _, std::ptr::from_mut(ifr)) };
        if r < 0 { Err(failed()) } else { Ok(()) }
    }

    /// `SIOCETHTOOL` with `data`, whose first member is the command.
    fn ethtool<T>(name: &str, data: &mut T) -> io::Result<()> {
        let fd = socket()?;
        let mut ifr = request(name)?;
        ifr.ifr_ifru.ifru_data = std::ptr::from_mut(data).cast();
        ioctl(&fd, libc::SIOCETHTOOL, &mut ifr)
    }

    pub fn if_index(name: &str) -> io::Result<u32> {
        let fd = socket()?;
        let mut ifr = request(name)?;
        ioctl(&fd, libc::SIOCGIFINDEX, &mut ifr)?;
        // SAFETY: SIOCGIFINDEX wrote the `ifru_ifindex` member.
        u32::try_from(unsafe { ifr.ifr_ifru.ifru_ifindex }).map_err(io::Error::other)
    }

    pub fn get_ring(name: &str) -> io::Result<RingParam> {
        // The `repr(C)` struct is plain `u32` members, so all-zero is valid.
        let mut p = RingParam { cmd: ETHTOOL_GRINGPARAM, ..RingParam::default() };
        ethtool(name, &mut p)?;
        Ok(p)
    }

    pub fn set_ring(name: &str, rx: u32, tx: u32) -> io::Result<()> {
        let mut p = get_ring(name)?;
        p.cmd = ETHTOOL_SRINGPARAM;
        p.rx_pending = rx;
        p.tx_pending = tx;
        ethtool(name, &mut p)
    }

    pub fn get_coalesce(name: &str) -> io::Result<Coalesce> {
        let mut c = Coalesce { cmd: ETHTOOL_GCOALESCE, ..Coalesce::default() };
        ethtool(name, &mut c)?;
        Ok(c)
    }

    pub fn set_rx_usecs(name: &str, usecs: u32) -> io::Result<()> {
        let mut c = get_coalesce(name)?;
        c.cmd = ETHTOOL_SCOALESCE;
        c.rx_coalesce_usecs = usecs;
        ethtool(name, &mut c)
    }

    fn flags(name: &str) -> io::Result<(OwnedFd, libc::ifreq, libc::c_short)> {
        let fd = socket()?;
        let mut ifr = request(name)?;
        ioctl(&fd, libc::SIOCGIFFLAGS, &mut ifr)?;
        // SAFETY: SIOCGIFFLAGS wrote the `ifru_flags` member.
        let f = unsafe { ifr.ifr_ifru.ifru_flags };
        Ok((fd, ifr, f))
    }

    pub fn link_up(name: &str) -> io::Result<bool> {
        Ok(flags(name)?.2 & libc::IFF_UP as libc::c_short != 0)
    }

    pub fn set_link_up(name: &str, up: bool) -> io::Result<()> {
        let (fd, mut ifr, f) = flags(name)?;
        let up_bit = libc::IFF_UP as libc::c_short;
        ifr.ifr_ifru.ifru_flags = if up { f | up_bit } else { f & !up_bit };
        ioctl(&fd, libc::SIOCSIFFLAGS, &mut ifr)
    }

    const _: () = assert!(size_of::<RingParam>() == 36 && size_of::<Coalesce>() == 92);
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use std::io;

    use super::{Coalesce, RingParam};

    fn unsupported<T>() -> io::Result<T> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn if_index(_: &str) -> io::Result<u32> {
        unsupported()
    }
    pub fn get_ring(_: &str) -> io::Result<RingParam> {
        unsupported()
    }
    pub fn set_ring(_: &str, _: u32, _: u32) -> io::Result<()> {
        unsupported()
    }
    pub fn get_coalesce(_: &str) -> io::Result<Coalesce> {
        unsupported()
    }
    pub fn set_rx_usecs(_: &str, _: u32) -> io::Result<()> {
        unsupported()
    }
    pub fn link_up(_: &str) -> io::Result<bool> {
        unsupported()
    }
    pub fn set_link_up(_: &str, _: bool) -> io::Result<()> {
        unsupported()
    }
}

/// The index of interface `name` (`SIOCGIFINDEX`).
///
/// # Errors
/// `NotFound` when there is no such interface; otherwise the kernel's errno.
pub fn if_index(name: &str) -> io::Result<u32> {
    imp::if_index(name)
}

/// The current rx and tx ring sizes (`ETHTOOL_GRINGPARAM`).
///
/// # Errors
/// The kernel's errno; `EOPNOTSUPP` when the driver has no ring settings.
pub fn ring(name: &str) -> io::Result<(u32, u32)> {
    let p = imp::get_ring(name)?;
    Ok((p.rx_pending, p.tx_pending))
}

/// The largest rx and tx ring sizes the driver takes (`ETHTOOL_GRINGPARAM`).
///
/// # Errors
/// As [`ring`].
pub fn ring_max(name: &str) -> io::Result<(u32, u32)> {
    let p = imp::get_ring(name)?;
    Ok((p.rx_max_pending, p.tx_max_pending))
}

/// Sets the rx and tx ring sizes (`ETHTOOL_SRINGPARAM`, after a read); the other fields keep what the
/// read returned. The device may reset.
///
/// # Errors
/// The kernel's errno (`EPERM` without `CAP_NET_ADMIN`, `EINVAL` beyond the maximum, `ENOMEM`).
pub fn set_ring(name: &str, rx: u32, tx: u32) -> io::Result<()> {
    imp::set_ring(name, rx, tx)
}

/// The rx coalescing in microseconds (`ETHTOOL_GCOALESCE`).
///
/// # Errors
/// As [`ring`].
pub fn rx_usecs(name: &str) -> io::Result<u32> {
    Ok(imp::get_coalesce(name)?.rx_coalesce_usecs)
}

/// Sets the rx coalescing (`ETHTOOL_SCOALESCE`, after a read); the other fields keep what the read
/// returned.
///
/// # Errors
/// As [`set_ring`].
pub fn set_rx_usecs(name: &str, usecs: u32) -> io::Result<()> {
    imp::set_rx_usecs(name, usecs)
}

/// Whether `IFF_UP` is set (`SIOCGIFFLAGS`): the admin state, not the carrier.
///
/// # Errors
/// As [`if_index`].
pub fn link_up(name: &str) -> io::Result<bool> {
    imp::link_up(name)
}

/// Sets or clears `IFF_UP` (`SIOCSIFFLAGS`, after a read); the other flags keep their value.
///
/// # Errors
/// As [`set_ring`].
pub fn set_link_up(name: &str, up: bool) -> io::Result<()> {
    imp::set_link_up(name, up)
}

#[cfg(test)]
mod tests {
    use std::mem::{offset_of, size_of};

    use super::*;

    /// The values of `linux/ethtool.h` and `linux/sockios.h` (checked with a C compiler against the
    /// headers of Linux 6.x on x86_64): the structs are the kernel's, member for member. And the
    /// read ioctls reach the kernel on the loopback interface every host has: its index, its admin
    /// state, and the answer of a driver without ring settings (`EOPNOTSUPP`), not a refusal of the
    /// struct. Writes are not tried: they need `CAP_NET_ADMIN`.
    #[test]
    fn the_ioctl_structs_are_the_kernels() {
        assert_eq!(size_of::<RingParam>(), 36);
        assert_eq!(offset_of!(RingParam, rx_max_pending), 4);
        assert_eq!(offset_of!(RingParam, tx_max_pending), 16);
        assert_eq!(offset_of!(RingParam, rx_pending), 20);
        assert_eq!(offset_of!(RingParam, tx_pending), 32);
        assert_eq!(size_of::<Coalesce>(), 92);
        assert_eq!(offset_of!(Coalesce, rx_coalesce_usecs), 4);
        assert_eq!(
            [ETHTOOL_GRINGPARAM, ETHTOOL_SRINGPARAM, ETHTOOL_GCOALESCE, ETHTOOL_SCOALESCE],
            [0x10, 0x11, 0x0e, 0x0f]
        );
        #[cfg(target_os = "linux")]
        assert_eq!(
            [libc::SIOCETHTOOL, libc::SIOCGIFFLAGS, libc::SIOCSIFFLAGS, libc::SIOCGIFINDEX],
            [0x8946, 0x8913, 0x8914, 0x8933]
        );
        #[cfg(target_os = "linux")]
        {
            assert!(if_index("lo").unwrap() >= 1);
            assert!(link_up("lo").unwrap());
            assert_eq!(if_index("no-such-if").unwrap_err().kind(), io::ErrorKind::NotFound);
            let e = ring("lo").unwrap_err();
            assert!(matches!(e.raw_os_error(), Some(libc::EOPNOTSUPP | libc::EPERM)), "{e}");
        }
    }
}

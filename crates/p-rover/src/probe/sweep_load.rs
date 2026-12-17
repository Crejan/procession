//! The load of `probe nic-sweep` on the live host: synthetic frames of EtherCAT's ethertype from the
//! sender's interface to the receiver's over two `AF_PACKET` sockets, a sink that counts them, and
//! an RT hog on the dirty CPU. All of it runs as threads of the probe's process, so a probe that
//! dies takes its load with it. The frames carry a magic, the probe's pid and a sequence number and
//! no protocol payload; the sink counts only its own.
//!
//! A raw packet socket needs `CAP_NET_RAW`; without it [`open`] fails and the probe refuses before
//! it has changed anything.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use p_roc::{CpuSet, Policy, sys};

use super::nic_sweep::{Exchange, Load, Rig};

/// EtherCAT's ethertype: the frames look like the traffic the sweep stands in for.
const ETHERTYPE: u16 = 0x88A4;

/// The start of the payload of every frame of the sweep.
const MAGIC: &[u8; 4] = b"PRSW";

/// Ethernet header, magic, pid and sequence number.
const HEADER: usize = 14 + 4 + 4 + 8;

/// How long the sink keeps reading after the sender is done.
const DRAIN: Duration = Duration::from_millis(300);

/// The sockets and the identity of the sweep's frames.
#[derive(Debug)]
pub struct PacketRig {
    send: OwnedFd,
    recv: OwnedFd,
    source: [u8; 6],
}

/// Opens a packet socket for the sender and one for the receiver.
///
/// # Errors
/// The kernel's errno (`EPERM` without `CAP_NET_RAW`); `NotFound` for an interface that is not there.
pub fn open(sender: &str, receiver: &str) -> io::Result<PacketRig> {
    let source = mac(sender)?;
    let send = packet_socket(p_roc::ifctl::if_index(sender)?, None)?;
    let recv = packet_socket(p_roc::ifctl::if_index(receiver)?, Some(Duration::from_millis(50)))?;
    Ok(PacketRig { send, recv, source })
}

fn mac(name: &str) -> io::Result<[u8; 6]> {
    let text = std::fs::read_to_string(format!("/sys/class/net/{name}/address"))?;
    let bytes: Vec<u8> = text.trim().split(':').filter_map(|b| u8::from_str_radix(b, 16).ok()).collect();
    bytes.try_into().map_err(|_| io::Error::other(format!("{name}: no ethernet address")))
}

fn packet_socket(ifindex: u32, timeout: Option<Duration>) -> io::Result<OwnedFd> {
    let proto = ETHERTYPE.to_be();
    // SAFETY: socket takes only integers.
    let fd = unsafe { libc::socket(libc::AF_PACKET, libc::SOCK_RAW | libc::SOCK_CLOEXEC, i32::from(proto)) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just returned by socket and nobody else owns it.
    let fd = unsafe { OwnedFd::from_raw_fd(fd) };
    // SAFETY: an all-zero `sockaddr_ll` is valid; the members the kernel reads are set below.
    let mut addr: libc::sockaddr_ll = unsafe { std::mem::zeroed() };
    addr.sll_family = libc::AF_PACKET as u16;
    addr.sll_protocol = proto;
    addr.sll_ifindex = i32::try_from(ifindex).map_err(io::Error::other)?;
    // SAFETY: `addr` is a live `sockaddr_ll` and the length passed is its size.
    let r = unsafe {
        libc::bind(
            fd.as_raw_fd(),
            std::ptr::from_ref(&addr).cast(),
            std::mem::size_of::<libc::sockaddr_ll>() as libc::socklen_t,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    if let Some(t) = timeout {
        let tv = libc::timeval {
            tv_sec: t.as_secs() as libc::time_t,
            tv_usec: i64::from(t.subsec_micros()) as libc::suseconds_t,
        };
        // SAFETY: `tv` is a live `timeval` and the length passed is its size.
        let r = unsafe {
            libc::setsockopt(
                fd.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_RCVTIMEO,
                std::ptr::from_ref(&tv).cast(),
                std::mem::size_of::<libc::timeval>() as libc::socklen_t,
            )
        };
        if r < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(fd)
}

/// The calling thread on `cpu`, optionally FIFO at `priority`.
fn pin(cpu: u32, fifo: Option<u8>) -> io::Result<()> {
    let me = sys::gettid();
    sys::set_affinity(me, &[cpu].into_iter().collect::<CpuSet>())?;
    fifo.map_or(Ok(()), |p| sys::set_policy(me, Policy::Fifo, p))
}

fn frame(source: [u8; 6], size: usize, seq: u64) -> Vec<u8> {
    let mut f = vec![0u8; size.max(HEADER)];
    f[..6].fill(0xff);
    f[6..12].copy_from_slice(&source);
    f[12..14].copy_from_slice(&ETHERTYPE.to_be_bytes());
    f[14..18].copy_from_slice(MAGIC);
    f[18..22].copy_from_slice(&std::process::id().to_be_bytes());
    f[22..30].copy_from_slice(&seq.to_be_bytes());
    f
}

fn ours(f: &[u8]) -> bool {
    f.len() >= HEADER && &f[14..18] == MAGIC && f[18..22] == std::process::id().to_be_bytes()
}

fn sender(fd: &OwnedFd, source: [u8; 6], load: &Load, abort: &AtomicBool) -> io::Result<u64> {
    pin(load.sender_cpu, None)?;
    let period = Duration::from_secs(1) / load.freq_hz.max(1);
    let begun = Instant::now();
    let (mut next, mut seq) = (begun, 0u64);
    while !abort.load(Ordering::Relaxed) && begun.elapsed() < load.duration && load.max_frames.is_none_or(|m| seq < m) {
        for _ in 0..load.burst {
            if load.max_frames.is_some_and(|m| seq >= m) {
                break;
            }
            let f = frame(source, load.frame_bytes as usize, seq);
            // SAFETY: `f` is a live buffer and the length passed is its length.
            let n = unsafe { libc::send(fd.as_raw_fd(), f.as_ptr().cast(), f.len(), 0) };
            if n >= 0 {
                seq += 1;
            } else {
                let e = io::Error::last_os_error();
                // A full queue drops the frame; anything else (the link is down) ends the load.
                if !matches!(e.raw_os_error(), Some(libc::ENOBUFS | libc::EAGAIN | libc::EINTR)) {
                    return Err(e);
                }
            }
        }
        next += period;
        thread::sleep(next.saturating_duration_since(Instant::now()));
    }
    Ok(seq)
}

fn sink(fd: &OwnedFd, cpu: u32, sender_done: &AtomicBool) -> io::Result<u64> {
    pin(cpu, None)?;
    let mut buf = vec![0u8; 2048];
    let (mut got, mut done_at) = (0u64, None::<Instant>);
    loop {
        // SAFETY: `buf` is a live buffer and the length passed is its length.
        let n = unsafe { libc::recv(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
        if n > 0 && ours(&buf[..n as usize]) {
            got += 1;
        }
        if sender_done.load(Ordering::Acquire) && done_at.get_or_insert_with(Instant::now).elapsed() >= DRAIN {
            return Ok(got);
        }
    }
}

fn hog(cpu: u32, priority: u8, stop: &AtomicBool) -> io::Result<()> {
    pin(cpu, Some(priority))?;
    while !stop.load(Ordering::Relaxed) {
        std::hint::spin_loop();
    }
    Ok(())
}

impl Rig for PacketRig {
    fn exchange(&mut self, load: &Load, stop: &dyn Fn() -> bool) -> io::Result<Exchange> {
        let (abort, sender_done, hog_stop) = (AtomicBool::new(false), AtomicBool::new(false), AtomicBool::new(false));
        let (send, recv, source) = (&self.send, &self.recv, self.source);
        let hog_stop_ref = &hog_stop;
        thread::scope(|s| {
            let sink = s.spawn(|| sink(recv, load.sink_cpu, &sender_done));
            let hog = load.hog.map(|(cpu, prio)| s.spawn(move || hog(cpu, prio, hog_stop_ref)));
            let tx = s.spawn(|| sender(send, source, load, &abort));
            while !tx.is_finished() {
                if stop() {
                    abort.store(true, Ordering::Relaxed);
                }
                thread::sleep(Duration::from_millis(5));
            }
            let sent = tx.join().map_err(|_| io::Error::other("the sender thread panicked"))?;
            sender_done.store(true, Ordering::Release);
            let received = sink.join().map_err(|_| io::Error::other("the sink thread panicked"))?;
            hog_stop.store(true, Ordering::Relaxed);
            if let Some(h) = hog {
                h.join().map_err(|_| io::Error::other("the hog thread panicked"))??;
            }
            Ok(Exchange { sent: sent?, received: received? })
        })
    }
}

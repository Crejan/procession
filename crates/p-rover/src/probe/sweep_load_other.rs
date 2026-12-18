//! `probe nic-sweep`'s load on a host that is not Linux: there is none. Packet sockets of EtherCAT's ethertype
//! (`AF_PACKET`) exist only on Linux, so [`open`] always fails and the probe refuses in words before it has changed
//! anything, as it does on a Linux host without `CAP_NET_RAW`. The same names as [`super`]'s Linux module, so
//! the probe is one piece of code on both.

use std::io;

use super::nic_sweep::{Exchange, Load, Rig};

/// No value exists: there is no packet socket to hold.
#[derive(Debug)]
pub enum PacketRig {}

/// Always fails.
///
/// # Errors
/// `Unsupported`, with the reason in words.
pub fn open(_sender: &str, _receiver: &str) -> io::Result<PacketRig> {
    Err(io::Error::new(io::ErrorKind::Unsupported, "raw packet sockets exist only on Linux"))
}

impl Rig for PacketRig {
    fn exchange(&mut self, _load: &Load, _stop: &dyn Fn() -> bool) -> io::Result<Exchange> {
        match *self {}
    }
}

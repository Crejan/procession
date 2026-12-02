//! Evidence that a fieldbus master runs: packet sockets bound to a fieldbus
//! ethertype or a fieldbus interface, a NIC bound to a kernel-bypass driver,
//! a master kernel module. Read from `/proc/net/packet`, `/sys/class/net`,
//! `/sys/bus/pci/devices` and `/sys/module`; no privilege needed.

use serde::Serialize;

use crate::error::Error;
use crate::net::{self, SocketKind};
use crate::pci;
use crate::root::{Root, Scan, Unreadable};

/// Ethertypes of fieldbus protocols: EtherCAT, PROFINET RT.
pub const ETHERTYPES: [u16; 2] = [0x88a4, 0x8892];

/// Kernel modules of the IgH EtherCAT master.
pub const MASTER_MODULES: [&str; 2] = ["ec_master", "ec_generic"];

/// One piece of evidence.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Evidence {
    /// A packet socket bound to a fieldbus ethertype.
    EthertypeSocket {
        /// Socket inode.
        inode: u64,
        /// The ethertype.
        ethertype: u16,
    },
    /// A packet socket on a fieldbus interface; `ifindex` 0 is a socket on every interface.
    InterfaceSocket {
        /// Socket inode.
        inode: u64,
        /// The interface index.
        ifindex: u32,
        /// The interface name; `None` for `ifindex` 0.
        iface: Option<String>,
    },
    /// A network device bound to a kernel-bypass driver.
    BypassNic {
        /// PCI address.
        address: String,
        /// The driver.
        driver: String,
    },
    /// A master module is loaded or built in.
    Module {
        /// Its name.
        name: String,
    },
}

/// Every piece of evidence on the host. `is_fieldbus` says whether an
/// interface name is a fieldbus interface; with none configured, the
/// caller returns `false` for every name. A packet socket with `ifindex` 0
/// counts as on a fieldbus interface when `any_fieldbus` is set. Every
/// network device bound to a bypass driver counts: without a netdev its
/// interface name is not known. A source that cannot be read is listed in
/// the result, so a caller can refuse on what it could not check.
///
/// # Errors
/// Never fails as a whole: see [`Scan`].
pub fn evidence(root: &Root, is_fieldbus: impl Fn(&str) -> bool, any_fieldbus: bool) -> Result<Scan<Evidence>, Error> {
    let mut out = Scan::default();
    let packet = root.proc.join("net/packet");
    match crate::text::read_to_string(&packet) {
        Ok(text) => {
            let names = match net::ifindex_map(root) {
                Ok(m) => m,
                Err(e) => {
                    out.unreadable.push(Unreadable::new(root.sys.join("class/net").display().to_string(), &e));
                    Default::default()
                }
            };
            for (inode, kind) in net::parse_packet(&text) {
                let SocketKind::Packet { ethertype, ifindex } = kind else { continue };
                if ETHERTYPES.contains(&ethertype) {
                    out.items.push(Evidence::EthertypeSocket { inode, ethertype });
                }
                let iface = names.get(&ifindex).cloned();
                let on_fieldbus = if ifindex == 0 { any_fieldbus } else { iface.as_deref().is_some_and(&is_fieldbus) };
                if on_fieldbus {
                    out.items.push(Evidence::InterfaceSocket { inode, ifindex, iface });
                }
            }
        }
        // No CONFIG_PACKET: no packet socket can exist.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => out.unreadable.push(Unreadable::new(packet.display().to_string(), &e)),
    }
    match pci::network_devices(root) {
        Ok(scan) => {
            out.unreadable.extend(scan.unreadable);
            out.items.extend(
                scan.items
                    .into_iter()
                    .filter(|n| n.attached.is_bypass())
                    .map(|n| Evidence::BypassNic { driver: n.driver.unwrap_or_default(), address: n.address }),
            );
        }
        Err(e) => out.unreadable.push(Unreadable::new(root.sys.join("bus/pci/devices").display().to_string(), &e)),
    }
    for name in MASTER_MODULES {
        if root.sys.join("module").join(name).exists() {
            out.items.push(Evidence::Module { name: name.into() });
        }
    }
    Ok(out)
}

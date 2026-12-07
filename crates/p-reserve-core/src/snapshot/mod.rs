//! A snapshot as the source of a backup, on a Mac (`adr/mac-snapshots-through-a-root-helper.md`): a root helper takes,
//! mounts and removes APFS snapshots for the person's `preserve`, which reads its sources from the mount and
//! records them under their own paths; and the Full Disk Access check that comes before a run.
//!
//! What needs no Mac is here for every system and is tested with the commands faked: the protocol, the helper's logic
//! ([`helper`]), the real commands' argument lists ([`tools`]), the choice of a source's read path ([`source`]) and
//! the check ([`fda`]). The parts that touch libxpc are `daemon` (the helper's end) and `client` (preserve's end),
//! macOS only, on `p_ermit::xpc`.

pub mod fda;
pub mod helper;
pub mod machine;
pub mod protocol;
pub mod source;
pub mod tools;

#[cfg(target_os = "macos")]
pub mod client;
#[cfg(target_os = "macos")]
pub mod daemon;

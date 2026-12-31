// SPDX-License-Identifier: GPL-3.0-or-later
//! [`crate::mem`] on Linux: the port's own guarded access to the title's
//! memory. Only the port knows every mapping it made (its graphics driver's
//! included), so there is no second way around it: without a port nothing can
//! be read.

use std::sync::OnceLock;

use crate::mem::Region;

/// What a port's mod interface gives a mod.
pub trait Access: Send + Sync {
    /// Copies from `addr`; `false` if any byte is unreadable.
    fn read(&self, addr: usize, out: &mut [u8]) -> bool;
    /// Copies to `addr`; `false` if any byte is not writable. The page
    /// protection is never changed.
    fn write(&self, addr: usize, data: &[u8]) -> bool;
    /// `VirtualQuery` for `addr`.
    fn query(&self, addr: usize) -> Option<Region>;
}

static ACCESS: OnceLock<Box<dyn Access>> = OnceLock::new();

/// Takes the port's access. The first one stays: a process has one port.
pub(super) fn set_access(access: Box<dyn Access>) {
    let _ = ACCESS.set(access);
}

#[cfg(not(test))]
fn access() -> Option<&'static dyn Access> {
    ACCESS.get().map(|a| &**a)
}

/// The offline tests have no port: they look at their own process.
#[cfg(test)]
fn access() -> Option<&'static dyn Access> {
    Some(&**ACCESS.get_or_init(|| Box::new(crate::testmem::OwnProcess)))
}

pub fn write_bytes(addr: usize, bytes: &[u8]) -> bool {
    addr != 0 && addr.checked_add(bytes.len()).is_some() && access().is_some_and(|a| a.write(addr, bytes))
}

pub fn read_into(addr: usize, buf: &mut [u8]) -> bool {
    addr != 0 && addr.checked_add(buf.len()).is_some() && access().is_some_and(|a| a.read(addr, buf))
}

pub fn query(addr: usize) -> Option<Region> {
    access()?.query(addr)
}

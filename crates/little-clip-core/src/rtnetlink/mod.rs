//! Bounded, read-only Linux interface queries in the current network namespace.
mod codec;
mod socket;
pub use codec::{Address, Link};
pub use socket::Query;

#[derive(Debug, Default)]
pub struct Counter {
    pub bytes: u64,
    pub packets: u64,
    pub errors: u64,
    pub dropped: u64,
}

#[derive(Debug, Default)]
pub struct Traffic {
    pub index: u32,
    pub name: Vec<u8>,
    pub rx: Counter,
    pub tx: Counter,
}

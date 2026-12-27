//! Platform-independent engine behind NEXUS Desktop.
//!
//! Nothing in this crate knows about Android or JNI, so all of it is tested on the host.

pub mod archive;
pub mod entry;
pub mod error;
pub mod fuzzy;
pub mod index;
pub mod job;
pub mod ops;
pub mod preview;
pub mod sysinfo;

pub use entry::{list_dir, Entry, Kind, ListOptions, SortKey};
pub use error::{Error, ErrorKind, Result};
pub use job::Job;

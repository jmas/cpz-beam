//! cpz-beam: Beam, a small DLNA media server for the CardputerZero.
//!
//! The app chooses folders and starts the same binary as a helper process
//! with `--serve`. The helper answers SSDP discovery, serves folders over
//! HTTP and speaks the DLNA ContentDirectory protocol. The SDK draws the
//! screens.

#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod app;
pub mod backend;
pub mod config;
pub mod dlna;
pub mod format;
pub mod http;
pub mod router;
pub mod server;
pub mod ssdp;

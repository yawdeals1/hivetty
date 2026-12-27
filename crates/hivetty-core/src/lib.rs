//! Hivetty core: state model, OSC parsing, and IPC protocol types shared by the app and CLI.
pub mod approval;
pub mod auth;
pub mod chromium;
#[cfg(windows)]
pub mod conpty;
pub mod config;
pub mod hooks;
pub mod hostproto;
pub mod layout;
pub mod logfile;
pub mod model;
pub mod osc;
pub mod pathenv;
pub mod paths;
pub mod protocol;
pub mod redact;
pub mod remote;
pub mod session;
pub mod template;

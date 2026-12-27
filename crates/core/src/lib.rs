//! RAVNUX Mail core. Author: RAVNUX
//!
//! On the mail server only what the user chose is changed, deleted or moved.
//! Deleted messages go to the trash first.

pub mod auth;
pub mod book;
pub mod compose;
pub mod desk;
pub mod discover;
pub mod engine;
pub mod html;
pub mod imap;
pub mod message;
pub mod net;
pub mod oauth;
pub mod pgp;
pub mod safety;
pub mod secret;
pub mod smtp;
pub mod store;
pub mod update;
pub mod moves;
pub mod notify;
#[cfg(windows)]
pub mod win;
pub mod preview;
pub mod scan;
pub mod sign;
mod strip;
mod watch;
mod zip;
pub mod picture;
pub mod util;
pub mod wkd;
mod web;
pub mod vault;

pub mod lang;
pub use lang::{lang, set_lang, t, Lang};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub type Res<T> = Result<T, String>;

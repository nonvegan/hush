#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod cache;
pub mod config;
pub mod engine;
pub mod instance;
pub mod lyrics;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod model;
pub mod net;
pub mod requests;
pub mod secret;
pub mod soloist;
pub mod startup;

mod icon;
mod icons;
mod theme;
mod tray;
pub mod ui;
pub mod window;

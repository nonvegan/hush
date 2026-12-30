#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod cache;
pub mod clock;
pub mod config;
pub mod engine;
pub mod hearing;
pub mod instance;
pub mod lyrics;
#[cfg(any(test, feature = "mock"))]
pub mod mock;
pub mod model;
pub mod net;
pub mod recent;
pub mod requests;
pub mod secret;
pub mod soloist;
pub mod startup;
pub mod update;

mod icon;
mod icons;
#[cfg(any(windows, test))]
mod media;
#[cfg(any(windows, test))]
mod taskbar;
mod theme;
mod tray;
pub mod ui;
pub mod window;

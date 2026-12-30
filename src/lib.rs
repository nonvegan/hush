#![forbid(unsafe_code)]

pub mod api;
pub mod auth;
pub mod cache;
pub mod clock;
pub mod config;
pub mod engine;
#[cfg(feature = "desktop")]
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
#[cfg(feature = "desktop")]
pub mod startup;
#[cfg(feature = "desktop")]
pub mod update;

#[cfg(feature = "desktop")]
mod icon;
#[cfg(feature = "desktop")]
mod icons;
#[cfg(all(feature = "desktop", any(windows, test)))]
mod media;
#[cfg(all(feature = "desktop", any(windows, test)))]
mod taskbar;
#[cfg(feature = "desktop")]
mod theme;
#[cfg(feature = "desktop")]
mod tray;
#[cfg(feature = "desktop")]
pub mod ui;
#[cfg(feature = "desktop")]
pub mod window;

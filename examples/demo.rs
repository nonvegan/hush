//! The real window with a made-up library. No account and no internet needed.
//!
//!     cargo run --release --features mock --example demo

use hush::config::{Config, Paths};
use hush::mock::{Mock, covers};
use hush::net::Net;
use hush::secret::{Secret, Vault};
use hush::window::Start;
use std::time::{Duration, Instant};

fn main() -> eframe::Result {
    let root = std::env::temp_dir().join("hush-demo");
    let paths = Paths::under(&root);
    let vault = Vault::file_only(paths.config.clone());
    let config = Config { client_id: "0123456789abcdef0123456789abcdef".into(), ..Config::default() };
    paths.save(&config).expect("the temporary folder is writable");
    vault.save(&Secret::new("made-up".into())).expect("the temporary folder is writable");
    // About as slow as Spotify on a good connection.
    let mock = Mock::start(covers(), Duration::from_millis(70));
    let started = Instant::now();
    let result =
        hush::window::run(Net::mock(mock.port), vault, paths, Start { timing: Some(started), ..Start::default() });
    let _ = std::fs::remove_dir_all(root);
    result
}

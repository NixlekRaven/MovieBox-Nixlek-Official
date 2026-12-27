#[cfg(target_os = "android")]
compile_error!(
    "Android / Termux support is temporarily paused in MovieBox-Nixlek v0.1.42. This target is not supported."
);

pub mod cache;
pub mod config;
pub mod download;
pub mod download_tools;
pub mod favorites;
pub mod history;
pub mod intro;
pub mod logging;
pub mod models;
pub mod net;
pub mod player;
pub mod providers;
pub mod proxy;
pub mod service;
pub mod tui;
pub mod updater;

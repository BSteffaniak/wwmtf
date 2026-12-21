//! Words with More Than Friends on Android.
//!
//! The app is a native client of the wwmtf server: every page, move and form
//! goes to the server, which answers with views instead of HTML, and Android's
//! own views show them. The server's shared-state stream keeps lobbies and games
//! live, as in a browser. The game stays server-authoritative; nothing about it
//! runs on the phone.
//!
//! The server's address is fixed when the library is built, from
//! `WWMTF_SERVER_URL`. It defaults to the development server on the machine
//! running the Android emulator.

#![cfg_attr(feature = "fail-on-warnings", deny(warnings))]
#![warn(clippy::all, clippy::pedantic, clippy::nursery, clippy::cargo)]
#![allow(clippy::multiple_crate_versions)]

use std::sync::Arc;

use hyperchad::router::remote::RemoteOrigin;
use hyperchad_renderer_android::{AppConfig, AppEnvironment, AppRoutes};

/// The server the app talks to: `WWMTF_SERVER_URL` at build time, or the
/// development server as the emulator reaches its host (`10.0.2.2`).
pub const SERVER_URL: &str = match option_env!("WWMTF_SERVER_URL") {
    Some(url) => url,
    None => "http://10.0.2.2:8343",
};

/// The app as the Android host runs it. The session cookie is kept in the app's
/// private files, so the player stays signed in across restarts.
///
/// # Panics
///
/// * If the HTTP client cannot be created
#[must_use]
pub fn app(environment: &AppEnvironment) -> AppConfig {
    let origin = Arc::new(
        RemoteOrigin::new(SERVER_URL)
            .expect("HTTP client for the wwmtf server")
            .with_cookie_file(environment.data_dir.join("cookies")),
    );
    AppConfig {
        routes: AppRoutes::Remote(origin.clone()),
        initial_route: "/".to_owned(),
        background: None,
        // The server's shared-state stream keeps games and lobbies live.
        live: Some(origin),
        // The server sends its breakpoints with its views.
        responsive_triggers: std::collections::BTreeMap::new(),
    }
}

hyperchad_renderer_android::export_app!(app);

//! Words with More Than Friends on Android and iOS.
//!
//! The app is a native client of the wwmtf server: every page, move and form
//! goes to the server, which answers with views instead of HTML, and the
//! platform's own views show them. The server's shared-state stream keeps
//! lobbies and games live, as in a browser. The game stays server-authoritative;
//! nothing about it runs on the phone.
//!
//! Built for Android, the library exports the app to `HyperChad`'s Android
//! toolkits (Views and Compose), or with the `flutter` feature to Flutter;
//! built for iOS, to its iOS toolkits. `hyperchad-app` builds the apps around
//! it (see the `[package.metadata.hyperchad.app]` in its manifest).
//!
//! The server's address is fixed when the library is built, from
//! `WWMTF_SERVER_URL`. It defaults to the development server on the machine
//! running the emulator or simulator.

#![cfg_attr(feature = "fail-on-warnings", deny(warnings))]
#![warn(clippy::all, clippy::pedantic, clippy::nursery, clippy::cargo)]
#![allow(clippy::multiple_crate_versions)]

use std::path::Path;
use std::sync::Arc;

use hyperchad::router::remote::RemoteOrigin;
// Both hosts run the same native session, so they take the same configuration.
use hyperchad_renderer_android::{AppConfig, AppRoutes};

/// The server the app talks to: `WWMTF_SERVER_URL` at build time, or the
/// development server as the emulator or simulator reaches its host.
pub const SERVER_URL: &str = match option_env!("WWMTF_SERVER_URL") {
    Some(url) => url,
    None => DEVELOPMENT_SERVER_URL,
};

/// Android's emulator reaches its host at `10.0.2.2`; iOS's simulator shares
/// its host's network.
const DEVELOPMENT_SERVER_URL: &str = if cfg!(target_os = "android") {
    "http://10.0.2.2:8343"
} else {
    "http://localhost:8343"
};

/// The app as a platform host runs it. The session cookie is kept in
/// `data_dir`, the app's private files, so the player stays signed in across
/// restarts.
///
/// # Panics
///
/// * If the HTTP client cannot be created
#[must_use]
pub fn app(data_dir: &Path) -> AppConfig {
    let origin = Arc::new(
        RemoteOrigin::new(SERVER_URL)
            .expect("HTTP client for the wwmtf server")
            .with_cookie_file(data_dir.join("cookies")),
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

#[cfg(all(target_os = "android", not(feature = "flutter")))]
hyperchad_renderer_android::export_app!(
    |environment: &hyperchad_renderer_android::AppEnvironment| app(&environment.data_dir)
);

// Flutter on Android: HyperChad's C interface, as on iOS. The Android host
// still brings the HTTPS verification its `remote` feature sets up.
#[cfg(all(target_os = "android", feature = "flutter"))]
hyperchad_renderer_native::export_ffi_app!(
    |environment: &hyperchad_renderer_native::ffi::AppEnvironment| app(&environment.data_dir)
);

#[cfg(target_os = "ios")]
hyperchad_renderer_ios::export_app!(|environment: &hyperchad_renderer_ios::AppEnvironment| app(
    &environment.data_dir
));

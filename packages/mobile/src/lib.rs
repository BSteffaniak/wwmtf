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
//! The app asks to show notifications and registers for push (Firebase on
//! Android, Apple's push service on iOS); it sends its registration with every
//! page request, so the server knows which player's turns and invitations to
//! push to the phone.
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
use hyperchad_notifications::{Channel, Event, Importance};
// Firebase is the push provider on Android: depending on it puts it in the app.
use hyperchad_notifications_fcm as _;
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
    notifications(&origin);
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

/// The request header the server reads the phone's push registration from
/// (the server's `REGISTRATION_HEADER`).
const REGISTRATION_HEADER: &str = "x-push-registration";

/// Sets up the turn and invitation notifications: their channels, the
/// permission to show them, and push, whose registration goes to the server
/// with every page request from then on.
fn notifications(origin: &Arc<RemoteOrigin>) {
    // The server's channel ids (its `push_channels`).
    hyperchad_notifications::define_channel(&Channel {
        id: "turns".to_owned(),
        name: "Turns".to_owned(),
        description: Some("When it's your turn, and when a game ends".to_owned()),
        importance: Importance::High,
    });
    hyperchad_notifications::define_channel(&Channel {
        id: "invitations".to_owned(),
        name: "Invitations".to_owned(),
        description: Some("When someone invites you to a game".to_owned()),
        importance: Importance::High,
    });
    let origin = origin.clone();
    hyperchad_notifications::on_event(move |event| match event {
        Event::Registered(registration) => {
            let value = format!("{}:{}", registration.provider, registration.token);
            origin.set_header(REGISTRATION_HEADER, Some(&value));
        }
        Event::RegistrationFailed { provider, error } => {
            log::warn!("push registration with {provider} failed: {error}");
        }
        _ => {}
    });
    hyperchad_notifications::request_permission();
    hyperchad_notifications::register_push();
}

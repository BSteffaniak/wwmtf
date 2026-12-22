# Words with More Than Friends

A private, asynchronous multiplayer word-tile game built in Rust with HyperChad.

Authenticated players can create configurable private lobbies, invite multiple participants, choose board and tile-supply settings, and manually start deterministic server-authoritative games. Public board, scores, turn state, activity, and standings are shared while each participant receives only their own private rack.

The repository is under active implementation. See `INVARIANTS.md` for durable architectural boundaries, `PERSISTENCE.md` for replay/payload compatibility rules, `DEPLOYMENT.md` for runtime and recovery obligations, and `AGENTS.md` for contributor validation requirements.

## Mobile apps

`packages/mobile` is the game on Android and iOS as a native client of the server: the server answers its requests with HyperChad views instead of HTML, and each platform's own views show them (HyperChad's Android Views and UIKit toolkits). The game stays server-authoritative; nothing about it runs on the phone. The server's address is fixed at build time (`WWMTF_SERVER_URL`), defaulting to the development server on the machine running the emulator or simulator.

There's no Android or iOS project to keep: HyperChad's `hyperchad-app` generates one for each build from the crate's `[package.metadata.hyperchad.app]` (name, ids, icon, the `wwmtf://` link the Google sign-in returns through). Install it from the HyperChad revision `Cargo.lock` pins, then build from this repository:

```sh
cargo install --locked --git https://github.com/MoosicBox/MoosicBox \
    --rev "$(grep -m1 -o 'MoosicBox.git?branch=master#[0-9a-f]*' Cargo.lock | cut -d'#' -f2)" hyperchad_app_cli
hyperchad-app run -p wwmtf_mobile --toolkit android-views   # in MoosicBox's `nix develop .#android-emulator` shell
hyperchad-app run -p wwmtf_mobile --toolkit ios-uikit       # in MoosicBox's `nix develop .#ios` shell, with Xcode
```

`WWMTF_SERVER_URL=https://...` sets the server; other toolkits (`android-compose`, `ios-swiftui`, ...) work too.

Releases are automatic (`.github/workflows/mobile.yml`): every push to `master` that changes the apps builds the Android APK for the production server, signs it, and replaces the [`android-latest` release](https://github.com/BSteffaniak/wwmtf/releases/tag/android-latest), whose QR code installs it on a phone ([direct link](https://github.com/BSteffaniak/wwmtf/releases/download/android-latest/wwmtf-android.apk)). Each build's version code is the commit count, so it installs over earlier ones. The signing key is the repository secrets `WWMTF_ANDROID_KEYSTORE_BASE64` and `WWMTF_ANDROID_KEYSTORE_PASSWORD`, backed up in `~/.config/wwmtf/android`; losing it means users must uninstall to update. The iOS app is built for the Simulator in CI; distributing it needs an Apple Developer account.

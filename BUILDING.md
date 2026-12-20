# Building

The product is the Android APK. The same code also runs on a Linux, Windows or
macOS machine, which is how it is developed and tested; there are no desktop
packages.

## Android

`android/` is a Gradle project around the same game: `crates/app` built as a
`cdylib` per ABI, loaded by `RugenActivity` (a `NativeActivity`).

Needs JDK 17+, the Android SDK (platform 36, NDK 27.3.13750724; `ANDROID_HOME`
or `android/local.properties`) and the Rust targets:

```sh
rustup target add aarch64-linux-android          # x86_64-linux-android for emulators
reference/fetch.sh mugen && scripts/stage-data.sh # the MUGEN base data goes into the APK
cd android && ./gradlew assembleRelease           # -PrugenAbis=arm64-v8a,x86_64
# app/build/outputs/apk/release/app-release.apk
```

Without `ANDROID_KEYSTORE`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS`
and `ANDROID_KEY_PASSWORD` the APK is signed with the machine's debug key: an
APK signed with another key does not install over it. The `versionCode` comes
from the version in `Cargo.toml` and `-PrugenBuild=<n>`.
`RUGEN_OFFICIAL_KEY` works as for the other systems (see below). The
`APK Android` workflow builds the same APK on every push to `main` and puts it
on the `android-latest` pre-release; the keystore goes into the secrets
`ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and
`ANDROID_KEY_PASSWORD`.

How it differs from the desktops:

- Player files (`chars/`, `stages/`, `music/`, `rugen.toml`, replays) are in the
  `Wugen` folder of the shared storage once the player allowed it
  (`SetupActivity`, `Storage`), else in
  `Android/data/io.github.wanderlanlima.wugen/files`, deleted with the app. The
  `+` on the title imports `.zip`, `.rgc` and `.rgs` through the system's file picker;
  `.rar` has no extractor there.
- `motif/` and `data/` are one zip in the APK, unpacked on the first launch
  and after an update that changed it.
- Fights show an on-screen pad (`crates/app/src/touch.rs`, `[touch]` in
  `rugen.toml`: `pad`, `scale`, `opacity`), menus take taps and drags.
  `RUGEN_TOUCH=1` turns both on on a desktop, and
  `RUGEN_HARNESS_TOUCH=90:down:0:640:360,95:up:0:640:360` scripts fingers.
- Gamepads come through the activity (`crates/app/src/android.rs`), not gilrs.
- `Updater` reads `update.json` from the `android-latest` release, downloads the
  APK and hands it to Android's installer. Android only accepts an APK signed
  with the installed one's key: updates need the fixed keystore above.
- `MANAGE_EXTERNAL_STORAGE` and `REQUEST_INSTALL_PACKAGES` are restricted on
  Google Play: a Play build would have to do without them.
- Logs: `adb logcat -s RustStdoutStderr`.

## On a desktop

Stable Rust 1.85+ (`rustup`), then `RUGEN_TOUCH=1 cargo run -p rugen` (the
variable turns the touch controls on).

Only Linux needs anything beyond the Rust toolchain (gamepad + audio backends).

| OS | Install |
|----|---------|
| Fedora | `sudo dnf install systemd-devel alsa-lib-devel` |
| Debian / Ubuntu | `sudo apt install libudev-dev libasound2-dev` |
| Arch | `sudo pacman -S systemd alsa-lib` |
| Windows | nothing |
| macOS | nothing |

## Reference content

`reference/fetch.sh` downloads MUGEN 1.1b1, the official docs, Ikemen GO source and its v1.0.0 content pack. Needed for the test fixtures and the frame-diff harness, not for building.

## Checks CI runs

```
cargo fmt --all --check
cargo clippy --workspace --all-targets
cargo test --workspace
```

## Official server

The official rugen server is baked into the game at **compile time** (one
place: `crates/fair/src/trust.rs`, `OFFICIAL_SERVER` / `OFFICIAL_KEY`):

| variable | meaning | default |
|---|---|---|
| `RUGEN_OFFICIAL_SERVER` | address pinned first in ONLINE, default feed source of community servers | `https://play.rugen.dev` |
| `RUGEN_OFFICIAL_KEY` | the official server's Ed25519 **public** key (64 hex digits or base64) | the development key (see below) |

```sh
RUGEN_OFFICIAL_KEY=<public key hex> cargo build --release -p rugen
```

The default key is a **development key whose private half is public**
(`DEV_SIGNING_SEED` in `trust.rs`, used by tests and local servers): a build
without `RUGEN_OFFICIAL_KEY` trusts anybody who copies that seed, so never
ship one. Before the first release with the official server:

1. Generate the key pair once: `rugen-server --gen-key` prints
   `RUGEN_SIGNING_KEY=<seed>` (secret) and `RUGEN_OFFICIAL_KEY=<public>`.
2. Give the **seed** to the official server only (secret env
   `RUGEN_SIGNING_KEY` or a `signing.key` file in its data volume; see the
   rugen-server deploy guide). Never commit it.
3. Set the **public** key as the repository variable `RUGEN_OFFICIAL_KEY`
   (Settings > Secrets and variables > Actions > Variables); without it the
   workflow uses the public key of play.rugen.dev, the server the game lists
   first.
   `RUGEN_OFFICIAL_SERVER` overrides the address the same way.

Local testing against your own servers: run one `rugen-server` with
`RUGEN_SIGNING_KEY=<DEV_SIGNING_SEED>` (it becomes "official" for a default
build) and point the game at it with
`RUGEN_OFFICIAL_SERVER=http://127.0.0.1:8080 cargo build --release -p rugen`.

Signed statements are Ed25519 (ring) over canonical JSON: keys sorted by
bytes, no whitespace, integers only, serde_json string escaping; the signed
message is `rugen-signed-v1\n<purpose>\n<payload>` (purposes `truth`,
`verdict`, `result`, `identity`). Feeds expire (3 days, at most 7) and are
never accepted with a lower sequence than the one already held.

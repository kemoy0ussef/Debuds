# Debuds

A minimalist, zero-bloat companion monorepo for **Redmi Buds 6 Play** — pairing a native Kotlin/Compose Android app with a zero-GPU, pure-Rust Desktop suite (Windows & Linux).

Debuds monitors Left, Right, and Charging Case battery levels (including charging states and last-known case persistence) and toggles Low-Latency (Gaming) Mode with optional auto-enable on connect over the earbuds' native Bluetooth Classic RFCOMM protocol.

## Repository Layout

```text
Debuds/
├── android/               # Native Kotlin + Jetpack Compose Android app
├── desktop/               # Pure-Rust workspace (debuds, debuds-core, debuds-daemon, debuds-ui)
│   ├── crates/
│   │   ├── debuds/        # Thin multi-call binary entrypoint (Debuds.exe / debuds)
│   │   ├── debuds-core/   # Protocol codec, state machine, formatting, IPC, storage
│   │   ├── debuds-daemon/ # Headless Bluetooth + system tray daemon library
│   │   └── debuds-ui/     # On-demand CPU-rendered native window & tray popup library
│   └── packaging/
│       ├── windows/       # Inno Setup 6 installer script (debuds.iss)
│       └── linux/         # Freedesktop .desktop entry, icon, and user-local installer
├── assets/                # Shared visual assets (icon.svg)
├── docs/                  # Reverse-engineered protocol & hardware specification
└── protocol-vectors/      # Cross-platform binary test vectors (vectors.json)
```

## Architecture Highlights

### Android (`android/`)
- **Pure Kotlin & Jetpack Compose** with Material 3 and Material You Dynamic Color (plus monochrome fallback).
- **Quick Settings Tile** for one-tap Low-Latency toggling and live battery glance.
- **4 responsive home-screen widgets** covering compact and wide layouts.
- **User-unlocked background Bluetooth engine (guards against Direct-Boot locked storage)** using paired Classic RFCOMM sockets with automatic reconnection and stale case-battery recall.
- **Minimal permission footprint**: zero `INTERNET`, `BLUETOOTH_SCAN`, or Location permissions.

### Desktop — Windows & Linux (`desktop/`)
- **Multi-call single binary (`Debuds.exe` / `debuds`)** over four focused crates (`debuds`, `debuds-core`, `debuds-daemon`, `debuds-ui`), preserving split-process runtime isolation for minimal idle memory and instant teardown:
  - `debuds --background` (`debuds-daemon`): headless single-threaded Tokio runtime using raw Win32/Winsock Bluetooth or Linux `AF_BLUETOOTH` / `zbus` (BlueZ + StatusNotifierItem / XDG Portal) and a native System Tray icon. On Windows, DirectWrite (`dwrite.dll`) and DWM (`dwmapi.dll`) are loaded dynamically only by UI windows, so the background daemon never maps them into memory.
  - `debuds` / `debuds --popup` / `debuds --menu` (`debuds-ui`): on-demand pure-`std` UI process (zero `tokio` dependencies in `debuds-ui`, no WebView, no GPU context — **0 MB VRAM**) powered by `tiny-skia` + DirectWrite/`ab_glyph` CPU rendering over raw Win32, X11, and Wayland shells.
  - `debuds --quit`: gracefully shuts down a running background daemon over IPC without autostarting it (used by the Windows installer/uninstaller).
- **Cross-platform NDJSON IPC** over Windows Named Pipes and Unix Domain Sockets, keeping the daemon alive in the tray when the UI window closes.
- **Opt-in "Start at login" toggle** (OFF by default) in the Main window, cleanly managing `HKCU\...\Run\Debuds` on Windows and `~/.config/autostart/debuds.desktop` on Linux.
- **Lightweight std-only diagnostics**: fatal errors are appended to `<app_data_dir>/debuds.log` (auto-rolled at 256 KiB); set `DEBUDS_LOG=1` to include debug diagnostics.

## Measured Footprint (Release)

Measured on Windows x64 against release builds (`cargo build --release --workspace` and `./gradlew assembleRelease`):

| Metric | Measured Value |
| --- | --- |
| Android Release APK (`app-release-unsigned.apk`) | **1.35 MB** (1,414,642 bytes) |
| Windows Single Binary (`debuds.exe` / `Debuds.exe`) | **1.30 MB** (1,367,040 bytes) |
| Daemon Idle RAM (Windows, 2s settle) | **1.75 MB** Private / **8.18 MB** Working Set |
| UI Open RAM (Windows, 1s settle) | **3.59 MB** Private / **11.81 MB** Working Set |
| UI Cold Start to Window (`HWND` ready) | **199 ms** |
| GPU / VRAM Usage | **0 MB** (CPU software rasterization) |

## Build & Test

### Desktop (Windows & Linux)

```bash
cd desktop

# Format check, unit + protocol vector tests, and strict lints
cargo fmt --all --check
cargo test --workspace --all-features
cargo clippy --workspace --all-targets --all-features -- -D warnings

# Optimized release binary (desktop/target/release/)
cargo build --release --workspace
```

On Linux, install the release binary, Freedesktop launcher, and icon to `~/.local`:

```bash
./desktop/packaging/linux/install.sh
```

### Android

```bash
cd android

# Unit tests, Android lint, and release APK
./gradlew testDebugUnitTest
./gradlew lintDebug
./gradlew assembleRelease
```

On Windows PowerShell (using Android Studio's bundled JBR):

```powershell
cd android
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
.\gradlew testDebugUnitTest
.\gradlew lintDebug
.\gradlew assembleRelease
```

## Signing & Releases

### Local Android Keystore Setup

Android release signing checks environment variables first (`KEYSTORE_FILE`, `KEYSTORE_PASSWORD`, `KEY_ALIAS`, `KEY_PASSWORD`) and falls back to `android/keystore.properties` (`storeFile`, `storePassword`, `keyAlias`, `keyPassword`). When neither is configured, `./gradlew assembleRelease` falls back to an unsigned APK so contributors can still build locally.

Generate a one-time PKCS12 release keystore outside the repository (Windows PowerShell):

```powershell
& "C:\Program Files\Android\Android Studio\jbr\bin\keytool.exe" -genkeypair `
  -v -storetype PKCS12 `
  -keystore "$env:USERPROFILE\.debuds-release.jks" `
  -alias debuds `
  -keyalg RSA -keysize 4096 -validity 10000
```

Optionally create `android/keystore.properties` (git-ignored) for local signed builds:

```properties
storeFile=C:\\Users\\<you>\\.debuds-release.jks
storePassword=<store-password>
keyAlias=debuds
keyPassword=<key-password>
```

> Never commit `.jks`, `.keystore`, or `keystore.properties` files.

### Automated GitHub Releases

`.github/workflows/release.yml` builds Android, Windows x64 (Inno Setup installer + portable zip), and Linux x86_64 release artifacts with `SHA256SUMS.txt` and build provenance attestations:

- **Windows Installer:** `Debuds-<tag>-windows-x64-setup.exe` — per-user Inno Setup 6 installer (Start Menu integration, optional Desktop shortcut, graceful `--quit` on upgrade/uninstall, and autostart cleanup).
- **Windows Portable:** `Debuds-<tag>-windows-x64-portable.zip` — standalone `Debuds.exe` with no installation required.
- **Linux Tarball:** `Debuds-<tag>-linux-x86_64.tar.gz` — single `debuds` binary, `.desktop` entry, SVG icon, and `./install.sh` (automatically cleans up legacy `debuds-daemon` / `debuds-ui` binaries on upgrade).
- **Android APK:** `Debuds-<tag>-android.apk` (or `-unsigned.apk` when signing secrets are omitted).

Configure these four repository secrets to enable signed Android releases (otherwise an unsigned APK is uploaded with a warning):

- `ANDROID_KEYSTORE_BASE64` — base64-encoded contents of your PKCS12 keystore
- `ANDROID_KEYSTORE_PASSWORD` — keystore store password (mapped to `KEYSTORE_PASSWORD`)
- `KEY_ALIAS` — signing key alias
- `KEY_PASSWORD` — signing key password

Publish a release by pushing a version tag:

```bash
git tag v1.0.0 && git push --tags
```

### Verifying Downloads

Verify archive checksums against `SHA256SUMS.txt`:

```bash
# Linux / macOS
sha256sum -c SHA256SUMS.txt

# Windows PowerShell
Get-FileHash .\Debuds-v1.0.0-windows-x64-setup.exe -Algorithm SHA256
Get-FileHash .\Debuds-v1.0.0-windows-x64-portable.zip -Algorithm SHA256
```

Verify the Android APK's SHA-256 signing certificate fingerprint (using `apksigner` from the Android SDK `build-tools`):

```bash
apksigner verify --print-certs Debuds-v1.0.0-android.apk
```

Compare the printed `Signer #1 certificate SHA-256 digest` with your expected release fingerprint.

## Protocol & Hardware Reference

Both Android and Desktop implementations share a single source of truth for the Redmi Buds 6 Play RFCOMM binary protocol:

- Specification & hardware notes: [`docs/PROTOCOL_AND_HARDWARE_KNOWLEDGE.md`](docs/PROTOCOL_AND_HARDWARE_KNOWLEDGE.md)
- Shared golden test vectors: [`protocol-vectors/vectors.json`](protocol-vectors/vectors.json)

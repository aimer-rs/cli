[← Back to README](../README.md)

# Command Reference

- [`aimer create`](#aimer-create)
- [`aimer init`](#aimer-init)
- [`aimer run`](#aimer-run)
- [`aimer build`](#aimer-build)
- [`aimer check`](#aimer-check)
- [`aimer assemble`](#aimer-assemble)
- [`aimer package`](#aimer-package)
- [`aimer doctor`](#aimer-doctor)
- [`aimer inspect`](#aimer-inspect)
- [`aimer components`](#aimer-components)
- [`aimer update`](#aimer-update)
- [`aimer clean`](#aimer-clean)
- [`aimer migrate`](#aimer-migrate)
- [`aimer completions`](#aimer-completions)
- [`aimer mcp`](#aimer-mcp)
- [`aimer skill`](#aimer-skill)
- [`aimer sessions`](#aimer-sessions)

---

## `aimer create`

Scaffolds a new Aimer project with target configurations, templates, and platform build directories.

```bash
aimer create <PROJECT_NAME>
```

---

## `aimer init`

Turns an existing Cargo project into an Aimer project. It asks the same questions as `aimer create` and generates the
same `Aimer.toml` and `builds/<platform>/` scaffolds, but works in place: your sources and README are left alone, and
`Cargo.toml` (an Aimer-capable `[lib]`, the `aimer` dependency and the
[debug profile](QUICK_START.md#debug-build-profile) Aimer needs) and `.gitignore` are only extended. In a workspace
member the profile is not written; `init` prints the lines to add to the workspace root instead.
It refuses to run on a project that already has an `Aimer.toml` (use `aimer migrate`) or to replace an existing
`builds/<platform>/` folder.

```bash
aimer init [PATH]
```

**Arguments:**

- `[PATH]`: Cargo project directory (defaults to the current directory).

Your entry point still has to start the app, as in the `aimer create` template (`#[aimer::main]` and
`AimerApp::start(...)`).

---

## `aimer run`

Builds, packages, and executes the project with an interactive developer console. By default the console is rendered
inline: finished stages scroll into your terminal history while the active stage and a hotkey bar stay at the bottom.
Use `--tui` for the full-screen console, or `--no-tui` for plain logs. When stdin or stdout is not a terminal (CI, an
IDE run window, a pipe), `aimer run` prints plain logs automatically.

```bash
aimer run [OPTIONS]
```

**Options:**

| Option                | Flag | Description                                                                                        |
|:----------------------|:-----|:---------------------------------------------------------------------------------------------------|
| `--target`            | `-t` | Specify the target platform directly (`macos`, `windows`, `linux`, `android`, `ios`, `web`)        |
| `--device`            | `-d` | Target a specific device ID without prompting                                                      |
| `--package`           | `-p` | Select an Aimer package in a Cargo workspace                                                       |
| `--release`           | `-r` | Build and package with release optimizations                                                       |
| `--tui`               |      | Use the full-screen TUI console instead of the default inline console (conflicts with `--no-tui`)  |
| `--no-tui`            |      | Disable the interactive console and stream plain logs to stdout/stderr (ideal for CI and IDEs)     |
| `--no-mcp`            |      | Disable the background private MCP control session                                                 |
| `--verbose`           |      | Enable debug-level CLI logging                                                                     |
| `-Z <FEATURE>`        |      | Enable an unstable feature; needs `aimer +nightly run`                                             |

### Unstable: shared crate cache

```bash
aimer +nightly run -Z crate-cache
```

Compiles each dependency once and reuses it in every project that builds it the same way: same version, features,
profile, target and toolchain. It speeds up the first build of a project and builds after
`cargo clean`, not rebuilds after an edit. For now it covers macOS debug builds.

- Compiled crates are kept in `~/.aimer/cache/crates`, up to 10 GB; the least recently used go first.
- A path dependency from outside the workspace, such as `../aimer`, is reused only while the contents of every source
  file it was compiled from are the same. The 3 latest versions of each are kept, with
  what the compiler needs to rebuild the newest one quickly after an edit.
- The C code of the TLS library (`aws-lc-sys`) is compiled once per C compiler and SDK version. With custom C settings
  such as `CC` or `CFLAGS` it is compiled by the project.
- The app itself, the members of its workspace, and other build scripts are always compiled by the project.
- It is off for a build that already has `RUSTC_WRAPPER` set.
- `aimer clean --crate-cache` empties it.

See [Interactive Developer Console](CONSOLE.md) for keyboard shortcuts.

---

## `aimer build`

Compiles the Rust crate for the specified target without assembling a full platform package or launching the app.

```bash
aimer build [OPTIONS]
```

**Options:**

| Option      | Flag | Description                                                                           |
|:------------|:-----|:--------------------------------------------------------------------------------------|
| `--target`  | `-t` | Target platform to compile for (defaults to `[build].default_target` in `Aimer.toml`) |
| `--package` | `-p` | Select an Aimer package in a Cargo workspace                                        |
| `--release` | `-r` | Compile with release optimizations                                                    |

---

## `aimer check`

Runs `cargo check` in the current Cargo workspace, optionally for another target. It does not need an `Aimer.toml`, so
it also works on the framework workspace itself.

```bash
aimer check [OPTIONS] [-- <CARGO_ARGS>...]
```

**Options:**

| Option                  | Flag | Description                                                              |
|:------------------------|:-----|:-------------------------------------------------------------------------|
| `--target`              | `-t` | Rust target triple to check for, e.g. `x86_64-unknown-linux-gnu`         |
| `--package`             | `-p` | Check only this package                                                  |
| `--workspace`           |      | Check every package in the workspace                                     |
| `--all-targets`         |      | Check libraries, binaries, examples, tests and benches                   |
| `--tests`               |      | Check the tests too                                                      |
| `--features`            | `-F` | Features to enable, comma separated                                      |
| `--all-features`        |      | Enable every feature                                                     |
| `--no-default-features` |      | Disable the default features                                             |
| `--release`             | `-r` | Check with the release profile                                           |
| `--locked`              |      | Fail instead of updating `Cargo.lock`                                    |

Anything after `--` is passed to `cargo check` as it is, e.g. `aimer check -- --lib --message-format short`.

**Cross checks.** A check compiles no code for your crates to run, but it does run every build script, and C
dependencies such as `aws-lc-sys` compile C for the *target* there. So a cross check needs a C toolchain for the target:

| Target                                  | What `aimer check` uses                                                      |
|:----------------------------------------|:-----------------------------------------------------------------------------|
| `*-linux-android`                       | The Android NDK's compilers (offers to install the NDK when it is missing)   |
| Linux, from another OS or architecture  | `cargo-zigbuild check`, when `cargo-zigbuild` and zig are installed          |
| `*-windows-gnu`, from another OS        | `cargo-zigbuild check`                                                       |
| `*-windows-msvc`, from another OS       | `cargo xwin check`, when `cargo-xwin` is installed                           |
| Anything else                           | Plain `cargo check`                                                          |

When the helper is missing the check still runs as plain `cargo check`, since a package without C build scripts passes
anyway; if it fails, the message names what to install. `aimer components add zig zigbuild xwin` installs all three
(see [`aimer components`](#aimer-components)). The Rust target itself must be installed
(`rustup target add <triple>`); `aimer check` tells you when it is not.

---

## `aimer assemble`

Assembles the distributable platform bundle (e.g. `.app`, `.apk`, `.ipa`, or static web directory).

```bash
aimer assemble [OPTIONS] <PLATFORM>
```

**Arguments:**

- `<PLATFORM>`: Target platform to bundle (`macos`, `windows`, `linux`, `android`, `ios`, `web`).

**Options:**

- `-r, --release`: Assemble in release mode for production distribution.
- `-p, --package <NAME>`: Select an Aimer package in a Cargo workspace.

Run, build, and assemble discover Aimer projects from `Aimer.toml` or `aimer.toml` files in the Cargo workspace. From
the workspace root, a single Aimer package is selected automatically. If there are multiple, use `-p` or `--package`.

**Examples:**

```bash
# Assemble release macOS .app bundle
aimer assemble macos --release

# Assemble release Android .apk
aimer assemble android --release

# Assemble Web distribution files
aimer assemble web --release

# Select one Aimer package in a workspace
aimer assemble android -p moewmoew
```

**Live activities (iOS).** When the project's `Cargo.toml` turns on the `live-activity` feature of `aimer` (or
depends on `aimer_live_activity`), the iOS build sets up the Swift side by itself and says what it changed:

- `builds/ios/<package>/AimerLiveActivityBridge.swift` and `AimerLiveActivityAttributes.swift`, added to the app target;
- `builds/ios/<package>LiveActivity/`, a widget extension that holds only a live activity, with its own `Info.plist`;
- `NSSupportsLiveActivities` in the app's `Info.plist`;
- the extension target in `project.pbxproj`, built and embedded with the app. Its bundle identifier is the app's with
  `.LiveActivity` added, so that App ID and a signing profile have to exist before the app ships.

Existing files are never overwritten, so the generated SwiftUI in `AimerLiveActivityWidget.swift` can be edited into
the app's own layout. A second build changes nothing. A project file that has moved too far from the scaffold is left
untouched and the build prints what to add by hand.

---

## `aimer package`

Builds the app and wraps it in a distributable package:

| Platform | Formats (the first is the default)         | Host    |
| -------- | ------------------------------------------ | ------- |
| macOS    | `dmg`, `pkg`, `tar.gz`, `zip`              | macOS   |
| iOS      | `ipa`                                      | macOS   |
| Android  | `aab`, `apk`                               | any     |
| Linux    | `appimage`, `tar.gz`, `zip`                | Linux   |
| Windows  | `exe`, `msi`, `zip`                        | Windows |

Desktop targets are never cross-compiled, so Linux and Windows packages are made on their own platform.

```bash
aimer package [OPTIONS] <PLATFORM>
```

**Arguments:**

- `<PLATFORM>`: Target platform to package: `macos`, `ios`, `android`, `linux` or `windows`.

**Options:**

- `-f, --format <FORMAT>`: Package format: `dmg` or `pkg` on macOS (default `dmg`), `ipa` on iOS (default), `aab` or
  `apk` on Android (default `aab`), `appimage`, `tar.gz` or `zip` on Linux (default `appimage`), `exe`, `msi` or `zip` on
  Windows (default `exe`). `tar.gz` also works on macOS, and `zip` on macOS, Linux and Windows.
- `-r, --release`: Package a release build. This is the default, so the flag only states it explicitly.
- `--debug`: Package a debug build instead (macOS and iOS; Android packages are always release builds). Cannot be
  combined with `--release`.
- `-p, --package <NAME>`: Select an Aimer package in a Cargo workspace.
- `--sign`: macOS: code-sign the app and the package (see [Signing and notarization](#signing-and-notarization)).
- `--notarize`: macOS: sign, then have Apple notarize the package and staple the ticket. Implies `--sign`.
- `--upload`: iOS: upload the build to App Store Connect (see [iOS and the App Store](#ios-and-the-app-store)).

Unlike `build` and `assemble`, `package` builds in release mode unless `--debug` is given, since a package is meant for
distribution.

Every package is written to **`builds/dist/<release|debug>/`**, whatever the platform. Files are named
`<name>-<version>.<ext>` on Apple platforms and Android, with the architecture added on Linux and Windows, where `<name>`
is the application name and `<version>` comes from `Aimer.toml` (omitted when empty). The folder is in the scaffolded
`.gitignore`, and `aimer clean` removes it.

- **`dmg`**: a compressed disk image holding the `.app` next to an `Applications` shortcut. Opening it shows an install
  window ("To install, drag *App* to Applications") whose background gradient is tinted with the colors of the app's
  icon. The image is made with `diskutil image` (macOS releases without it fall back to `hdiutil` and a plain image).
  Finder records the window layout, so styling needs a logged-in macOS session and, the first time, permission for the
  terminal to control Finder. When Finder is unavailable, or a volume with the app's name is already mounted, a warning
  is printed and a plain image is created instead.
- **`pkg`**: a flat installer that places the `.app` in `/Applications` (`pkgbuild`). The package identifier and version
  are read from the app's `Info.plist`.

- **`tar.gz`** and **`zip`**: the `.app` in an archive, at the top level as `<Name>.app`, for download pages and package
  managers. The zip is written by `aimer` itself and keeps permissions and symbolic links; the `.tar.gz` is made by `tar`.

Without `--sign`, packages are not code-signed or notarized, so other Macs show a Gatekeeper warning when opening them.

**Examples:**

```bash
# Release .dmg (the default format and the default mode)
aimer package macos

# Release .pkg installer
aimer package macos -f pkg

# Signed, notarized and stapled .dmg
aimer package macos --notarize

# Debug build, e.g. to try the installer layout quickly
aimer package macos --debug
```

### Windows

`aimer package windows` builds the app and packages the portable bundle (the folder `aimer assemble windows` makes: the
executable, the registered assets, `app.ico` and the manifest).

```bash
aimer package windows              # <name>-<version>-<arch>-setup.exe
aimer package windows -f msi       # <name>-<version>-<arch>.msi
aimer package windows -f zip       # <name>-<version>-windows-<arch>.zip
```

- **`exe`** (default): a setup program built by [Inno Setup](https://jrsoftware.org/isdl.php) (6.3 or later) from a
  generated script. It installs **per user** by default, without an administrator prompt, and offers an all-users install
  in a dialog. It adds a Start menu entry, an optional desktop shortcut, an uninstaller with the app icon, and a "launch"
  checkbox on the last page.
- **`msi`**: a Windows Installer package built by the [WiX Toolset](https://wixtoolset.org) v4 or later (`wix build`,
  installed with `dotnet tool install --global wix`; WiX 3's `candle` and `light` are not supported) from a generated
  source. It installs **per machine** under `Program Files`, the form IT departments deploy with Group Policy or Intune,
  and adds a Start menu shortcut. The `version` in `Aimer.toml` must fit an MSI version, `major.minor.build` up to
  `255.255.65535` (a suffix such as `-beta` is dropped); a version that does not fit is reported before the build.
- **`zip`**: the bundle in a folder named `<package>-<version>`, zipped. No tool is needed.

Things to know:

- **The tools are not downloaded by `aimer package`.** Install them with
  [`aimer components add inno-setup wix`](#aimer-components) (into `~/.aimer`), or yourself. `ISCC.exe` is looked for in
  `AIMER_ISCC`, on `PATH`, then in `~\.aimer\innosetup` and the folders Inno Setup installs to
  (`Program Files (x86)\Inno Setup 6`, or `%LOCALAPPDATA%\Programs\Inno Setup 6`). `wix` is looked for in `AIMER_WIX`, on
  `PATH`, then in `~\.aimer\bin` and `%USERPROFILE%\.dotnet\tools`. A missing tool is reported, with the
  `aimer components add` command that installs it, before the build starts.
- **Upgrades.** Both installers carry an id derived from the app's `group` (or package name), the same on every build, so a
  newer installer replaces an installed copy instead of installing beside it. Keep `group` stable.
- **Not signed yet.** `--sign` is rejected for Windows, and an unsigned installer from an unknown publisher makes Windows
  SmartScreen show a warning.
- **The C runtime.** A Rust MSVC build needs the Visual C++ runtime on the user's machine. Link it statically
  (`-C target-feature=+crt-static`) or have users install the redistributable, or the app may not start.
- **Architecture.** File names carry it (`x64`, `arm64`); build on the architecture you ship.

### Linux

`aimer package linux` builds the app and packages the portable bundle (the folder `aimer assemble linux` makes: the
executable, the registered assets, the icon and the desktop entry).

```bash
aimer package linux               # <name>-<version>-<arch>.AppImage
aimer package linux -f tar.gz     # <name>-<version>-linux-<arch>.tar.gz
aimer package linux -f zip        # <name>-<version>-linux-<arch>.zip
```

- **`appimage`** (default): one file that runs on most distributions without installing. The bundle is laid out as an
  `AppDir` (the bundle under `usr/bin/`, plus the `AppRun` launcher, the desktop entry and the icon the format requires)
  and turned into an AppImage by [`appimagetool`](https://github.com/AppImage/appimagetool/releases). `aimer package`
  does not download it: run `aimer components add appimagetool` (into `~/.aimer/bin`), or install it yourself and put it
  on `PATH` as `appimagetool` (the release file `appimagetool-<arch>.AppImage` is also found), or set
  `AIMER_APPIMAGETOOL` to its path. It is looked for before the build starts. It is run with
  `APPIMAGE_EXTRACT_AND_RUN=1`, so it works without FUSE (containers, recent Ubuntu), and with `--no-appstream`, so
  `appstreamcli` is not needed.
- **`tar.gz`**: the bundle in a folder named `<package>-<version>`, compressed with `tar`. Unpack it anywhere and run the
  executable.
- **`zip`**: the same folder, zipped by `aimer` itself (no `zip` tool needed), keeping the executable's permissions.

Things to know:

- **Build on a Linux host.** Desktop targets are never cross-compiled. Build on the architecture you ship, since the file
  name carries it (`x86_64`, `aarch64`).
- **glibc.** The binary needs a glibc at least as new as the one it was built against, so build on an older distribution
  (or in a container) than the ones you want to support.
- **GPU drivers** (Vulkan or OpenGL) come from the user's system and are not bundled.
- **Icon.** The AppImage needs `builds/linux/app.png`, which the project scaffold provides. A bundle without one fails
  with a message that says so. A missing desktop entry is replaced by a minimal one.
- **AppImages are not signed**, and `--sign` is rejected for Linux.

### Android and Google Play

`aimer package android` builds the Rust library, then has Gradle build a **signed release** package: an **`.aab`** (the
Android App Bundle that Google Play requires for new apps, the default) or an **`.apk`** (`-f apk`, for installing
directly or for other stores).

```bash
aimer package android            # builds/dist/release/<name>-<version>.aab
aimer package android -f apk     # ... or an .apk
```

The generated project signs release builds with the debug key so they can run locally. `aimer package` replaces that with
your own key at build time (a Gradle init script), so the project does not change and existing projects work as they
are. Debug builds are not packaged; `aimer assemble android` makes those.

You need a keystore. `keytool -genkeypair -v -keystore upload.jks -alias upload -keyalg RSA -keysize 2048 -validity
10000` makes one. Names and paths go in `Aimer.toml`; **passwords are read from the environment only**:

```toml
[android]
version_code = 12                 # optional, see below

[android.signing]
keystore = "keys/upload.jks"      # relative to the project root
key_alias = "upload"
```

| Variable                          | Overrides / provides                                                   |
| --------------------------------- | ---------------------------------------------------------------------- |
| `AIMER_ANDROID_KEYSTORE`          | `keystore`                                                             |
| `AIMER_ANDROID_KEY_ALIAS`         | `key_alias`                                                            |
| `AIMER_ANDROID_KEYSTORE_PASSWORD` | the keystore password (required)                                       |
| `AIMER_ANDROID_KEY_PASSWORD`      | the key password; defaults to the keystore password                    |
| `AIMER_ANDROID_VERSION_CODE`      | `version_code`                                                         |

- **Checked first.** Before the build, the keystore must exist and open with the password and alias, so a mistake fails in
  seconds.
- **Version.** `versionName` is `version` from `Aimer.toml`. `versionCode` is `version_code` if set, otherwise
  `major * 1,000,000 + minor * 1,000 + patch` (`1.2.3` is `1002003`), which grows with every release of a normal version
  number. Google Play rejects an upload whose `versionCode` is not higher than the last one, so on CI set
  `AIMER_ANDROID_VERSION_CODE` to a build number.
- **Google Play signing.** For an `.aab`, sign with your **upload key**. With Play App Signing (the default for new apps),
  Google re-signs the app with the app signing key it holds. Keep the upload keystore safe: losing it means asking Google
  to reset the upload key.
- **ABI.** The library is built for `arm64-v8a`, as in `aimer assemble android`.
- **Uploading** the `.aab` to Play Console is not part of `aimer package` yet; upload it in the Play Console or with
  another tool.

### iOS and the App Store

`aimer package ios` follows Apple's own route, the one Xcode's Organizer uses: it builds the Rust library for devices,
**archives** the Xcode project, then **exports** the archive for a distribution method, which re-signs it and writes the
`.ipa`. Assets are copied into the archived app and the version from `Aimer.toml` becomes `CFBundleShortVersionString`.
iOS builds are always signed, so `--sign` is not needed.

```bash
# Archive and export an .ipa for App Store Connect
aimer package ios

# ... and upload it
aimer package ios --upload
```

You need an Apple Developer team. Names go in `Aimer.toml`:

```toml
[ios.signing]
team_id = "ABCDE12345"
method = "app-store-connect"      # or release-testing, enterprise, debugging
allow_provisioning_updates = true # see below
```

| Variable                                                       | Overrides                    |
| -------------------------------------------------------------- | ---------------------------- |
| `AIMER_IOS_TEAM_ID`                                            | `team_id`                    |
| `AIMER_IOS_EXPORT_METHOD`                                      | `method`                     |
| `AIMER_IOS_ALLOW_PROVISIONING_UPDATES`                         | `allow_provisioning_updates` |
| `AIMER_ASC_KEY`, `AIMER_ASC_KEY_ID`, `AIMER_ASC_ISSUER`        | an App Store Connect API key |

- **Signing is automatic.** Xcode picks the certificates and provisioning profiles. By default `xcodebuild` may not
  change your developer account, so a first build can stop with "No profiles for '*bundle id*' were found". Set
  `allow_provisioning_updates = true` to let it create the App ID and profiles (`-allowProvisioningUpdates`).
- **Credentials.** When Xcode is signed in to the developer account (Xcode, Settings, Accounts) nothing else is needed.
  On CI use an App Store Connect API key: the three `AIMER_ASC_*` variables, all or none. The key file is a `.p8` from
  *Users and Access, Integrations* in App Store Connect.
- **The bundle ID** is the `group` of `Aimer.toml`, and the app has to exist in App Store Connect before an upload.
- **`--upload`** runs a second export whose destination is App Store Connect. It needs the `app-store-connect` method
  and a release build. Xcode manages the build number on upload, so a repeated upload of the same version does not
  clash. The `.ipa` stays in `builds/dist/` either way.
- **The other methods** (`release-testing`, `enterprise`, `debugging`) only write the `.ipa`.

### Signing and notarization

`--sign` and `--notarize` need an Apple Developer account and, once per machine:

- a **Developer ID Application** certificate in the keychain (signs the app and the `.dmg`);
- for `.pkg`, also a **Developer ID Installer** certificate;
- for `--notarize`, notary credentials: a profile saved with `xcrun notarytool store-credentials <profile>`, or an App
  Store Connect API key.

Names and paths go in `Aimer.toml`; secrets never do:

```toml
[macos.signing]
identity = "Developer ID Application: Your Name (TEAMID)"
installer_identity = "Developer ID Installer: Your Name (TEAMID)" # .pkg only
entitlements = "builds/macos/App.entitlements"                     # optional
notary_profile = "aimer-notary"
```

Environment variables override the manifest, which suits CI:

| Variable                                                          | Overrides            |
| ----------------------------------------------------------------- | -------------------- |
| `AIMER_MACOS_SIGN_IDENTITY`                                       | `identity`           |
| `AIMER_MACOS_INSTALLER_IDENTITY`                                  | `installer_identity` |
| `AIMER_MACOS_ENTITLEMENTS`                                        | `entitlements`       |
| `AIMER_NOTARY_PROFILE`                                            | `notary_profile`     |
| `AIMER_NOTARY_KEY`, `AIMER_NOTARY_KEY_ID`, `AIMER_NOTARY_ISSUER`  | an API key, used instead of a profile when all three are set |

Before building, the command checks that the identities are in the keychain, that the entitlements file exists and that
the notary credentials are accepted, so a mistake fails in seconds instead of after the build or the notarization wait.

The steps, in order: sign the `.app` with the hardened runtime and verify it; build the `.dmg` (and sign it) or the
`.pkg` (signed by `pkgbuild`); with `--notarize`, submit it with `xcrun notarytool submit --wait`, then
`xcrun stapler staple`. Notarizing the package covers the app inside it; the app itself is not stapled separately.

A `.zip` or `.tar.gz` cannot carry a stapled ticket, so for those formats the **app** is notarized and stapled first
(submitted in a temporary zip), and the archive is made from the stapled app. The ticket therefore travels with the app
wherever the archive is unpacked.

---

## `aimer doctor`

Diagnoses your development environment, reporting installed compilers, platform SDK tools, and cross-compilation target
triples.

```bash
aimer doctor
```

**What it verifies:**

- Rust compiler (`rustc`) & Cargo
- Web bundler (`trunk`)
- Xcode Command Line Tools (`xcrun`)
- Android SDK & Bridge (`adb`, `gradle`)
- Host linkers (`cc`, `pkg-config`, MSVC `link`)
- Required `rustup` target triples for all supported platforms, providing copy-paste commands for missing targets

---

## `aimer devtools`

Also `aimer inspect`. Developer tools for the app a run session launched, in a window with a tab for each:

| Tab         | Shows                                                                                         |
|-------------|-----------------------------------------------------------------------------------------------|
| Inspector   | The widget tree: what is in it, where each element is, and what it says.                      |
| Performance | The last frames: rebuild, sync, draw and record on the UI thread, then encoding, GPU time and when each was on screen (macOS and iOS), with the slowest listed. Point at a bar to read it. |
| Resources   | CPU, resident memory and the widget tree's heap over time.                                    |
| Logs        | The run session's log, by level and by search.                                                |
| App         | Version, system, process, renderer and window, and a button that restarts the app.            |

The app times its frames only while the Performance tab is open, and its clicks are its own away from the Inspector.
A terminal shows the widget tree alone.

```bash
aimer devtools            # in the window if it can, else in this terminal
aimer devtools --tui      # in this terminal
aimer devtools --install  # build (or rebuild) the window, then open it
```

The window is not installed with `aimer`. The first `aimer inspect` on a machine with a display asks whether to build
it, which compiles the GUI framework and takes a while; a "no" is remembered. Over SSH, without `DISPLAY` or
`WAYLAND_DISPLAY` on Linux, or when the answer is no, the tree is shown in the terminal. `aimer components add
devtools`, `update devtools` and `remove devtools` manage it too.

Aimer records which framework the window was built from. When that differs from the one your `aimer` would build it
from, `aimer components list` marks it outdated. `aimer update` rebuilds an installed window when the new release uses
another framework, and leaves it alone otherwise. `aimer inspect` asks before rebuilding only when the window cannot
read your app and a rebuilt one could; an older window that still can is opened as it is. A change made in a local
framework checkout is not noticed, so use `aimer components update devtools --force` after one.

In the terminal: `↑`/`↓` move, `←`/`→` fold, `/` searches, `p` switches inspecting in the app off and on, `t` lists
off-screen elements too, `u` reads the tree again, `q` quits.

The window draws the tree with icons and lines joining siblings, lists the selected element's rectangle, identity and
text in a panel, and has a breadcrumb to it along the bottom. Its toolbar buttons collapse or expand the whole
tree, give each element its own line, switch inspecting, list off-screen elements, read the tree again and hide the
panel; rest the pointer on one to read what it does.

Both views follow the app:

- **Inspect:** while an inspector is connected, a click or tap in the app selects the element under it in the
  inspector and does **not** reach the app; hovering shows what would be selected. Scrolling and the keyboard still
  reach the app. `p`, the window's inspect button, `Esc` in the app, or a click on the app's inspector badge give the
  app its clicks back; `p`, the button or the badge take them again.
- **Highlight:** the element you move to (or point at, in the window) is boxed in the app, with its name and size. A
  line clicked in the window keeps its box after the pointer leaves. `Esc` in the terminal, or clicking the line again
  in the window, takes the box away.
- **Reload:** the tree is read again when the app's widgets are rebuilt or laid out again, and when it is restarted.

While an inspector is connected, the app shows a dark pink badge, dimmed while its clicks are its own. The app must be a debug build, and its `aimer` must
speak the same inspector protocol version; `aimer inspect` says which side to update otherwise. Options `--session` and
`--project` choose among several runs, as for `aimer tree`.

---

## `aimer components`

Manages the tools Aimer installs for itself. They live in Aimer's own directory, `~/.aimer`, separate from
`~/.cargo/bin` and from your Android SDK.

```bash
aimer components                      # list components and whether they are installed
aimer components list                 # same as above
aimer components add trunk wasm-pack  # install one or more components
aimer components add ndk              # download and install the latest Android NDK
aimer components add ndk@27           # a specific NDK (27, r27, 27.3 or a full version)
aimer components add ndk --accept-licenses  # accept the Android SDK licence without asking (CI)
aimer components add zig zigbuild xwin      # what `aimer check` needs to cross check Linux and Windows
aimer components add zig@0.15         # a specific Zig (0.15 picks the newest 0.15.x)
aimer components remove trunk         # uninstall one or more components
aimer components remove ndk           # remove every Aimer-managed NDK (ndk@27 removes just r27)
aimer components update               # bring every installed component up to date, except the NDK
aimer components update devtools      # rebuild one, only if it is outdated
aimer components update --force       # redo what is already up to date
```

With [shell completions](INSTALLATION.md#enable-shell-completions) enabled, <kbd>Tab</kbd> after
`aimer components add` suggests the available components, and after `aimer components remove` it
suggests the installed ones.

**Available components:**

| Component      | Installs                                  | Used for                                   |
|----------------|-------------------------------------------|--------------------------------------------|
| `ndk`          | Android NDK (stable r23+), to `~/.aimer/ndk/<version>` | Building Android targets      |
| `devtools`     | `aimer-devtools`, to `~/.aimer/bin`       | The window of `aimer devtools`             |
| `trunk`        | `trunk`                                   | Web (wasm) dev server and bundler          |
| `wasm-bindgen` | `wasm-bindgen-cli`                        | Web (wasm) JavaScript bindings             |
| `wasm-pack`    | `wasm-pack`                               | Web (wasm) package builder                 |
| `zig`          | Zig, to `~/.aimer/zig`                    | C compiler of `zigbuild`                   |
| `zigbuild`     | `cargo-zigbuild`                          | `aimer check` of Linux targets from another OS |
| `xwin`         | `cargo-xwin`                              | `aimer check` of Windows MSVC targets from another OS |
| `appimagetool` | `appimagetool`, to `~/.aimer/bin` (Linux only) | `aimer package linux` (`.AppImage`)   |
| `inno-setup`   | Inno Setup, to `~/.aimer/innosetup` (Windows only) | `aimer package windows` (`setup.exe`) |
| `wix`          | WiX Toolset (`dotnet tool`), to `~/.aimer/bin` (Windows only) | `aimer package windows -f msi` |

**How the cargo tools work:**

- `add` runs `cargo install --locked --root ~/.aimer <package>`, so the executable lands in `~/.aimer/bin`.
- `remove` runs `cargo uninstall --root ~/.aimer <package>`; a binary placed there by hand is simply deleted.
- When `~/.aimer/bin` exists, Aimer appends it to the end of `PATH` for its own commands, so a component is used
  whenever the same tool is not already on your `PATH`.

**How the package installer generators work:**

- `add appimagetool` downloads the `appimagetool-<arch>.AppImage` release from GitHub into `~/.aimer/bin/appimagetool`
  and makes it executable. `remove` deletes it.
- `add inno-setup` downloads Inno Setup's installer from jrsoftware.org and runs it silently for the current user into
  `~/.aimer/innosetup`. `remove` runs Inno's uninstaller and deletes the folder.
- `add wix` runs `dotnet tool install --tool-path ~/.aimer/bin wix`, so it needs the .NET SDK. `remove` runs
  `dotnet tool uninstall --tool-path ~/.aimer/bin wix`.
- Each one installs only on the operating system it is for; `aimer package` finds them there with no further setup.

**How the cross check tools work:**

- `zigbuild` and `xwin` are cargo tools like the ones above, installed as `cargo-zigbuild` and `cargo-xwin`.
  [`aimer check`](#aimer-check) uses them when you check a Linux or Windows target from another operating system.
- `zig` is downloaded from [ziglang.org](https://ziglang.org/download/): Aimer reads the release index, picks the newest
  stable release for your OS and CPU (or the one you named), verifies the archive's SHA-256 checksum, unpacks it with
  `tar` and moves it into `~/.aimer/zig`. Unlike the cargo tools it needs its whole folder (`lib` sits next to the
  executable), so Aimer appends `~/.aimer/zig`, as well as `~/.aimer/bin`, to the end of `PATH` for its own commands.
  `remove zig` deletes the folder. `zigbuild` needs `zig`, so install both.
- `xwin` downloads the Microsoft C runtime and Windows SDK (about 1 GB) the first time `aimer check` uses it, into your
  user cache directory, and does so without asking: `cargo-xwin`'s own terms say that using it accepts
  [Microsoft's licence](https://go.microsoft.com/fwlink/?LinkId=2086102).

**How the NDK works:**

- `add ndk` reads Google's Android repository manifest, picks the newest stable NDK for your OS (or the one you named),
  downloads the zip, verifies its SHA-1 checksum, unpacks it with `unzip` (`tar` on Windows) and moves it into
  `~/.aimer/ndk/<version>`. Nothing is left behind if the download fails.
- The NDK needs you to accept the Android SDK licence. Aimer prints it and waits: **press Enter to accept**, or type
  `n` to decline. An accepted licence is remembered in `~/.aimer/licenses`, so you are asked only once. Without a
  terminal (CI), pass `--accept-licenses`.
- Aimer finds the NDK from `ANDROID_NDK_HOME` and friends first, then your Android SDK, and finally `~/.aimer/ndk`,
  so an NDK you installed yourself always wins.
- When `aimer build` or `aimer assemble` targets Android and no NDK is found, Aimer offers to install one right
  there (press Enter to accept).

**General rules:**

- Removing a component that is not installed is a no-op; an unknown component name is an error.
- Only `ndk` accepts a `@version`.

---

## `aimer update`

Updates the `aimer` binary itself to the latest release published at
<https://github.com/aimer-rs/aimer-cli/releases>.

```bash
aimer update                 # install the latest release
aimer update --check         # only report whether a newer release exists
aimer update --to 0.9.1      # install a specific release (a downgrade is allowed)
aimer update --force         # reinstall even if the version is already installed
```

| Flag               | Description                                                   |
| ------------------ | ------------------------------------------------------------- |
| `--check`          | Report the latest version and exit without installing         |
| `--to <VERSION>`   | Install this release instead of the latest one (`v` is optional) |
| `--force`          | Install even when this version is already installed           |

How it works:

1. It asks the GitHub API for the latest release (or the one named with `--to`) and compares its version with the
   running one. Nothing happens when you are already up to date.
2. It downloads `aimer-<version>-<target>.tar.gz` (`.zip` on Windows) for your OS and CPU. Prebuilt targets are macOS
   on Apple silicon, Linux (`x86_64`, `aarch64`) and Windows (`x86_64`, `aarch64`).
3. The download is checked against the SHA-256 the release publishes (the `.sha256` file, or GitHub's digest). A
   mismatch aborts the update.
4. The archive is unpacked with the system `tar`, and the new binary is run with `--version` to make sure it starts.
5. Only then is the running binary replaced. On Windows the old file is first renamed to `aimer.exe.old`, because a
   running executable cannot be overwritten.

Notes:

- A binary built by cargo in a `target/debug` or `target/release` directory is never overwritten; rebuild it instead.
- If `aimer` lives in a folder you cannot write to, the error says so; rerun with the rights needed to modify it.
- Set `GITHUB_TOKEN` (or `GH_TOKEN`) if GitHub's anonymous rate limit stops the request.

---

## `aimer clean`

Removes build artifacts, generated files, intermediate libraries, and runs `cargo clean`.

```bash
aimer clean [--crate-cache]
```

Cleans:

- `builds/*/build/`
- `builds/android/app/build/` and `jniLibs/`
- `builds/web/pkg/` and `node_modules/`
- Cargo `target/` directory

With `--crate-cache` it removes only the compiled crates shared by all projects (see [`aimer run`](#aimer-run)).

---

## `aimer migrate`

Upgrades existing platform build scaffolds (`builds/<platform>/`) to the latest templates bundled with the current CLI
version while preserving your project settings and code.

```bash
aimer migrate <TARGET> [--force]
```

**Arguments:**

- `<TARGET>`: Platform to migrate (`macos`, `windows`, `linux`, `android`, `ios`, `web`, or `all`).

**Options:**

- `--force`: Also replace the scaffold files you may have edited (see below).

The latest scaffold is merged into `builds/<platform>/`; nothing is deleted. For each file of the scaffold:

- A file the project does not have yet is **added**.
- A file identical to the latest template is left alone.
- **Generated code** is always **refreshed**: `main.swift`, `AimerActivity.kt`, and the Gradle wrapper
  (`gradlew`, `gradlew.bat`, `gradle-wrapper.jar`, `gradle-wrapper.properties`).
- Any other file that differs from the template is treated as yours and **kept**. That covers `Info.plist`,
  `project.pbxproj` (signing team, bundle identifier), `AndroidManifest.xml`, `res/`, `build.gradle.kts`, icons,
  `Trunk.toml`, `index.html` and `RustLinkFlags.xcconfig`. The command lists these files so you can compare them with
  a freshly scaffolded project; `--force` replaces them with the latest template.

Files that are not part of the scaffold (build output such as `pkg/`, keystores, files you added) are never touched,
with or without `--force`.

---

## `aimer completions`

Generates dynamic, self-updating shell completion scripts.

```bash
aimer completions <SHELL> [--install]
```

**Arguments:**

- `<SHELL>`: Shell type (`bash`, `zsh`, `fish`, `elvish`, `powershell`).

**Options:**

- `--install`: Writes the completion file into the conventional user completion directory and prints activation hints.

---

## `aimer mcp`

> Included in default builds (the `mcp` feature); not available with `--no-default-features`. See [Installation](INSTALLATION.md).

Runs an MCP (Model Context Protocol) stdio server for workspace file, Cargo, and crate documentation tools. When the
selected project is an Aimer project with a live session, it also exposes session controls, app input, logs, and
resource monitoring. The adapter discovers the nearest `Aimer.toml` or `Cargo.toml` from its working directory. Use
`--attach` to select a specific live Aimer session when the project has more than one.

```bash
# Install MCP globally into AI agents (not bound to any project):
# (run without an agent to list the supported agents):
aimer mcp --install [<AGENT>[,<AGENT>...]]

# Print the global config entry to stdout without installing it
# (--json for Claude Code / Cursor, --toml for Codex):
aimer mcp <--json|--toml>

# Run the MCP stdio adapter. By default it shares one workspace host with
# other agents on the same workspace; --standalone keeps it in this process.
# --full-output disables compact tool output (same as AIMER_MCP_FULL_OUTPUT=1):
aimer mcp [--project <PATH>] [--attach <SESSION_ID>] [--full-output] [--standalone]
```

See [Model Context Protocol (MCP) Integration](MCP.md) for supported agents and the full tool list.

---

## `aimer skill`

Install or update Aimer's workflow skills in the selected agent's user-level skills directory.

```bash
aimer skill --install [<AGENT>[,<AGENT>...]]
```

Run `aimer skill --install` without an agent to list every supported agent and its skills directory (the agents and
global paths of the [Vercel skills agent list](https://github.com/vercel-labs/skills/blob/26dc8e4755a11fea22ed788256c3db50001b013d/docs/agents.md)).
For example, `aimer skill --install claude,codex` installs it for Claude Code and Codex. The command installs the
bundled app skill for each agent:

- `aimer-app/SKILL.md`: remotely run, drive, and observe a live Aimer app (screenshots, mouse, keyboard and touch
  input, logs, restart, resource usage).

---

## `aimer sessions`

Lists all live Aimer run sessions currently active on the machine.

```bash
aimer sessions [--project <PATH>] [--json]
```

**Options:**

- `--project <PATH>`: Restrict session discovery to a specific project directory.
- `--json`: Output session details in machine-readable JSON.

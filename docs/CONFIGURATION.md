[← Back to README](../README.md)

# Project Configuration (`Aimer.toml`)

The `Aimer.toml` manifest file resides at the root of every Aimer project and defines application metadata, build
preferences, and asset bundling.

```toml
[package]
# Application name: the bundle is shipped under it (e.g. `My Aimer App.app`)
# and it is the label shown under the launcher icon. It may contain spaces.
# The Cargo package in `Cargo.toml` keeps the project name.
name = "My Aimer App"
version = "0.1.0"
description = "A cross-platform GUI app built with Aimer"
author = "Your Name <you@example.com>"
group = "com.example.app"

# Optional: fields of [package] that debug builds (no --release) use instead.
# Every field is optional; one that is left out keeps its [package] value.
[profile.debug.package]
version = "0.1.0-debug"

[build]
# Default platform used by `aimer build` when no --target is specified
default_target = "macos"

# Files relative to the project root to bundle across all platforms,
# declared as `name = "path"`
[assets]
icon = "assets/icon.png"
data = "assets/data.json"

[fonts]
inter = "assets/fonts/Inter-Regular.ttf"

# What the app may access, written into Info.plist and AndroidManifest.xml on assemble.
# A string is the reason shown in the iOS and macOS permission prompt.
[permissions]
camera = "Scan QR codes to sign in"
internet = true

# The app icon: one square PNG, rendered into every platform's icon files on assemble.
[icons]
source = "assets/icon.png"

# Optional code signing for `aimer package --sign` (macOS), see docs/COMMANDS.md
[macos.signing]
identity = "Developer ID Application: Your Name (TEAMID)"
notary_profile = "aimer-notary"

# Optional signing and App Store distribution for `aimer package ios`, see docs/COMMANDS.md
[ios.signing]
team_id = "ABCDE12345"

# Optional signing for `aimer package android`; passwords come from the environment
[android.signing]
keystore = "keys/upload.jks"
key_alias = "upload"
```

---

## Assets Management

To bundle assets (images, fonts, JSON configuration) into your application across all supported targets:

1. Place your asset files inside your project directory (e.g. `assets/logo.png`).
2. Declare the paths under `[assets]` (and fonts under `[fonts]`) in `Aimer.toml` as `name = "path"` entries:

```toml
[assets]
image_1 = "assets/logo.png"
image_2 = "assets/banner.png"

[fonts]
font_1 = "assets/fonts/Inter-Regular.ttf"
```

When building or assembling for any target (macOS, iOS, Android, Desktop, Web), `aimer` automatically copies these files
into the native platform asset directory (e.g., Android `assets/`, macOS `.app/Contents/Resources/`, iOS bundle
resources, web dist). The asset path declared in `Aimer.toml` serves as the runtime lookup key in your Rust code.

---

## Version

`version` in `[package]` is the version of the app on every platform, and `aimer assemble`, `aimer run` and
`aimer package` write it into the platform files, replacing the placeholder the scaffold ships with:

| Platform | Written                                                                                                                                        |
| -------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| macOS    | `CFBundleShortVersionString` in `Info.plist`                                                                                                   |
| iOS      | `CFBundleShortVersionString` in `Info.plist`                                                                                                   |
| Android  | `versionName` and `versionCode` in `app/build.gradle.kts`; `versionCode` is `version_code` under `[android]`, else `major * 1,000,000 + minor * 1,000 + patch` |

- Apple versions are numbers and dots, so a suffix is dropped: `1.2.3-beta+4` is written as `1.2.3`. The build number
  (`CFBundleVersion`) stays whatever the project says.
- On Apple platforms the entry sits in a block between `aimer:version:start` and `aimer:version:end` comments, rebuilt on
  every assemble. The scaffold's own `CFBundleShortVersionString` becomes a comment, never deleted, and the build says so.
  On Android the two lines of `build.gradle.kts` are rewritten in place.
- A version with no `versionCode` (more than three parts, or a part above 999) is reported and leaves the project's own
  `versionCode`; set `version_code` under `[android]` to choose one.
- Linux and Windows have no file to write: their packages are named and versioned from `[package]` when packaged.

### Debug builds: `[profile.debug.package]`

The optional `[profile.debug.package]` table takes the same fields as `[package]` (`name`, `version`, `description`,
`author`, `group`). Builds without `--release` use the ones that are set and keep `[package]` for the rest; release builds
never read the table. Packaging commands read it the same way, so `aimer package --debug` is versioned from it.

```toml
[package]
name = "My Aimer App"
version = "1.4.0"

[profile.debug.package]
version = "1.4.0-debug"
```

Only `version` is written into the platform files. The app name, the bundle identifier and the Gradle `applicationId` are
fixed by the scaffold when the project is created, so the debug `name` and `group` apply to what is read from
`Aimer.toml` at packaging time (the Windows publisher and installer id, for example), not to the installed app's bundle.

---

## Permissions

Declare what the app may access once, under `[permissions]`. Every time the macOS, iOS or Android app is assembled
(`aimer assemble`, `aimer run`, `aimer package`), `aimer` writes the matching entries into `Info.plist` and
`AndroidManifest.xml`.

```toml
[permissions]
camera = "Scan QR codes to sign in"
microphone = "Record voice notes"
location = "Show nearby stores"
photos = "Pick a profile picture"
contacts = "Invite your friends"
internet = true

# Keys with no portable name
[ios.permissions]        # also [macos.permissions]
NSFaceIDUsageDescription = "Unlock the app"

[android.permissions]
uses = ["android.permission.VIBRATE"]
```

| Key          | `Info.plist` (iOS and macOS)           | `AndroidManifest.xml`                                          |
|--------------|----------------------------------------|----------------------------------------------------------------|
| `camera`     | `NSCameraUsageDescription`             | `CAMERA`                                                       |
| `microphone` | `NSMicrophoneUsageDescription`         | `RECORD_AUDIO`                                                 |
| `location`   | `NSLocationWhenInUseUsageDescription`  | `ACCESS_FINE_LOCATION`, `ACCESS_COARSE_LOCATION`               |
| `photos`     | `NSPhotoLibraryUsageDescription`       | `READ_MEDIA_IMAGES`, `READ_EXTERNAL_STORAGE` (up to API 32)    |
| `contacts`   | `NSContactsUsageDescription`           | `READ_CONTACTS`                                                |
| `internet`   | nothing                                | `INTERNET` (when `true`)                                       |

The string is the reason Apple shows (and requires) in the permission prompt; Android has no equivalent and ignores it.
`[ios.permissions]` and `[macos.permissions]` take raw `Info.plist` keys with string values and win over the portable
keys. `[android.permissions] uses` lists full permission names. Web and desktop targets ignore all of these.

### How the files are kept safe

`Info.plist` and `AndroidManifest.xml` stay your files. `aimer` never regenerates them; it only maintains one block,
between two marker comments, and rebuilds it from `Aimer.toml` on every assemble:

```xml
<!-- aimer:permissions:start: generated from [permissions] in Aimer.toml, edits between the markers are overwritten -->
<key>NSCameraUsageDescription</key>
<string>Scan QR codes to sign in</string>
<!-- aimer:permissions:end -->
```

- **Outside the markers is yours.** Nothing there is rewritten or reordered.
- **Your entry has the same value:** it is left alone and nothing is written for it.
- **Your `Info.plist` entry has another value:** `Aimer.toml` wins. Your entry is turned into a comment
  (`<!-- aimer:overridden by [permissions] in Aimer.toml: ... -->`), never deleted, and the build prints which key
  changed and from what to what.
- **An Android permission you already declared** is not declared a second time.
- **Removing a permission from `Aimer.toml`** removes it from the block on the next assemble. An entry that was
  commented out earlier stays a comment, so you can restore it by hand.
- A file that does not change is not rewritten, and a missing `Info.plist` or manifest is skipped with a warning.
- A start marker without its end marker (or the reverse) stops the sync with an error instead of guessing.

## Documents

`[[documents]]` declares the kinds of file the app opens. The system offers an app only the files it says it can open,
so without this a file dropped on the app's icon, or chosen in "Open With", is refused. Each entry is one kind of file:

```toml
[[documents]]
name = "Rust source file"      # what the system calls it
extensions = ["rs"]            # without the dot
role = "editor"                # "editor" (default) or "viewer"
# utis = ["public.source-code"]   # Apple type identifiers, optional on macOS
# mime_types = ["text/x-rust"]    # for Android, which names kinds of file by MIME type
```

An entry needs a `name` and at least one of `extensions`, `utis` and `mime_types`; an extension with a dot, a space or a
path in it stops the assemble with an error.

| Target  | Written as                                                                          | Needs                          |
|---------|-------------------------------------------------------------------------------------|--------------------------------|
| macOS   | `CFBundleDocumentTypes` in `Info.plist`, offered with rank `Alternate`              | `extensions` or `utis`         |
| iOS     | `CFBundleDocumentTypes` in `Info.plist`; iOS names a kind of file by type only      | `utis`                         |
| Android | `VIEW` intent filters on the activity (one for `mime_types`, one for `extensions`)  | `mime_types` or `extensions`   |

An entry a platform cannot declare is skipped there with a note, and still written everywhere else. iOS copies the
file into the app's `Documents/Inbox` before opening it, so the app receives a real path; on Android a file another app
shares as a `content:` URI is copied into the app's cache first, under its own name, for the same reason (a later file
with the same name replaces it).

**Existing iOS projects need one more key.** iOS hands a URL to the app's scene, not to an application delegate, so the
generated `main.swift` carries an `AimerSceneDelegate` that forwards it, and `Info.plist` has to name it. New projects
get `UISceneDelegateClassName` = `AimerSceneDelegate` under `UIApplicationSceneManifest` ›
`UISceneConfigurations` › `Default Configuration`; `aimer migrate ios` leaves an edited `Info.plist` alone, so add the
key by hand (or run `aimer migrate ios --force` if you have not customised the file). Without it files and links
still open the app but never reach it.

Each platform's entry sits in its own marked block, `aimer:documents:start` to `aimer:documents:end`, kept the way the
permissions block is (see above). If your `Info.plist` already declares `CFBundleDocumentTypes` yourself, `aimer` leaves
it alone and prints a note instead of writing a duplicate key.

The app receives the files through `aimer_events::file_open`: register a handler before the app runs to be offered each
one, and claim any that arrived earlier (the file that *launched* the app) when the first screen is built.

## Icons

Declare the app icon once, under `[icons]`. Every time the app is assembled (`aimer assemble`, `aimer run`,
`aimer package`), `aimer` renders it into the files each platform reads:

```toml
[icons]
source = "assets/icon.png"   # a square PNG, 1024×1024 or larger
```

| Platform | Files written                                                                              |
|----------|--------------------------------------------------------------------------------------------|
| macOS    | `builds/macos/<name>/Assets.xcassets/AppIcon.appiconset/icon_{16,32,64,128,256,512,1024}.png` |
| iOS      | `builds/ios/<name>/Assets.xcassets/AppIcon.appiconset/icon_1024.png`                       |
| Android  | `builds/android/app/src/main/res/mipmap-*/ic_launcher.png` (48 to 192px)                   |
| Linux    | `builds/linux/app.png` (512px)                                                             |
| Windows  | `builds/windows/app.ico` (16, 32, 48 and 256px)                                            |
| Web      | `builds/web/favicon.ico` and `builds/web/apple-touch-icon.png`                             |

These are the file names `aimer create` already scaffolds, so the asset catalogs and manifests keep pointing at them.

- **Without `[icons]`** nothing is generated and the icon files you have are never touched.
- **With `[icons]`** the source is the truth: the listed files are overwritten, so edit the source and not the files.
- The source has to be a square PNG. A source smaller than the largest size a platform shows is scaled up, with a
  warning. A source that is missing, not a PNG, or not square stops the build with an error.
- A platform that has not been scaffolded (no `builds/<platform>/`) is skipped with a warning.
- An iOS icon with transparent pixels is rendered as is, with a warning: App Store Connect rejects it. macOS icons
  use transparency for their shape, so only iOS is checked. The warning appears when the icons are rendered, not on
  runs `Aimer.lock` skips.

## Aimer.lock

`Aimer.lock`, next to `Aimer.toml`, records what the last assemble generated so that work that has not changed is
skipped. It covers the `Info.plist` and `AndroidManifest.xml` sync (`[permissions]` and `[[documents]]`) and the icons.

For each step it stores a fingerprint of what the output was made from (the `Aimer.toml` tables, the source image, the
`aimer` version) and of what was written. A step is skipped only when **both** still match, so it runs again when:

- `Aimer.toml` changes the relevant tables, or the source image changes;
- you upgrade `aimer`;
- a generated file is edited, deleted, regenerated by `aimer migrate` or restored from version control.

A skipped step reads nothing but the files it checks, resizes nothing and prints nothing. `Aimer.lock` is a cache and
never the source of truth: delete it, or leave a copy that cannot be read, and the next assemble does the work again.
It is only created once a step has run, and it holds hashes and paths only, so it is safe to commit or to ignore.

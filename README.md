# MApple Launcher

A lightweight Rust desktop launcher prototype for Minecraft Java Edition.

## License

The source code is publicly viewable but proprietary and not open source. All rights are reserved; see [LICENSE](LICENSE). Third-party components retain their own licenses.

## Build and run

Install the stable Rust toolchain from [rustup.rs](https://rustup.rs) and Node.js 20+, then run:

```sh
npm ci
npm run tauri dev
```

For a standalone executable launched directly with Cargo, build the frontend first. Repeat `npm run build` only after changing the UI; the generated frontend is embedded in the executable:

```sh
npm run build
cargo run --locked --release
```

The `custom-protocol` Cargo feature embeds `ui/dist` in the app, so standalone launches no longer need a Vite server on `localhost:1420`. Use `npm run tauri dev` for hot-reload development, or `npm run tauri build` for a release bundle. The React frontend is in `ui/` (Vite, TypeScript, Tailwind CSS, Framer Motion, and Lucide); the Tauri v2 configuration is in `tauri.conf.json`.

### Windows

Install Node.js 20+ and the stable Rust toolchain, then run the commands above in PowerShell or a Developer Command Prompt.

To build the Windows executable, run:

```powershell
npm ci
npm run tauri build -- --no-bundle
```

The executable is written to `target\release\mapple-launcher.exe`.
Release builds open as a GUI app without a console window; launching Minecraft also suppresses Java's console window.

Windows shows **Unknown publisher** for unsigned executables. The release workflow can sign the executable when the repository has `WINDOWS_CERTIFICATE_PFX_BASE64` and `WINDOWS_CERTIFICATE_PASSWORD` secrets set to an Authenticode certificate issued to MAppleStudio. Keep the certificate private; do not commit it. The `MAppleStudio` bundle publisher label does not replace code signing or guarantee SmartScreen reputation.

To cross-build the executable from Arch Linux, install LLVM, LLD, and Clang, then set up the Rust MSVC target and `cargo-xwin`:

```sh
sudo pacman -S --needed llvm lld clang
rustup target add x86_64-pc-windows-msvc
cargo install --locked cargo-xwin
export PATH="$HOME/.cargo/bin:$PATH"
npm ci
npm run build:windows
```

The cross-built executable is `target/x86_64-pc-windows-msvc/release/mapple-launcher.exe`. `cargo-xwin` downloads the Windows SDK on the first build. This command builds the `.exe` without an installer.

Minecraft also needs a Java runtime. Minecraft 26.x requires 64-bit Java 25 or newer; install [Eclipse Temurin 25 for Windows x64](https://adoptium.net/temurin/releases/?version=25&os=windows&arch=x64&package=jdk) before launching the game. Restart MApple after installing Java, or set the full path to `java.exe` under **Settings → Java runtime**. The launcher checks common Java install folders automatically.

On Windows, MApple passes all JVM, classpath, main-class, and game arguments through one Java argument file to avoid the Windows command-line length limit (Java 9+).

### Ubuntu

Install the native GUI build dependencies, Node.js, and Rust:

```sh
sudo apt update
sudo apt install build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev \
  libxrandr-dev libxi-dev libxcursor-dev libxinerama-dev libgl1-mesa-dev \
  libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf
```

Then run the build commands above. To launch the app, use a logged-in desktop session with X11 or Wayland.

### Arch Linux

Install the native GUI build dependencies, Node.js, and Rust:

```sh
sudo pacman -Syu --needed base-devel rust cargo pkgconf libx11 libxkbcommon wayland \
  libxrandr libxi libxcursor libxinerama mesa
```

Then run the build commands above from a logged-in desktop session with X11 or Wayland.

Tauri also requires WebKitGTK and the desktop indicator libraries:

```sh
sudo pacman -S --needed webkit2gtk-4.1 libayatana-appindicator librsvg
```

GitHub Actions builds and tests the project on Windows and Linux (Ubuntu) for every push and pull request. Build output is placed in `target/release/` (`mapple-launcher.exe` on Windows).

## Microsoft sign-in

Microsoft app registration is a one-time setup step, not a second sign-in method. In **Accounts**, choose **Set up Microsoft in browser**, register an app for personal Microsoft accounts, enable **Authentication → Advanced settings → Allow public client flows**, then paste its Application (client) ID into MApple. If the Microsoft portal reports `AADSTS50058`, sign in again in that browser. **Continue with Microsoft** then starts device-code sign-in and opens Microsoft's code page automatically; use a Microsoft account that owns Minecraft Java Edition. No password or client secret is requested. Access tokens stay in memory and you must sign in again after restarting MApple.

## Connecting Rust commands

The UI calls the existing Rust launcher logic through Tauri commands in `src/commands.rs`. Register commands in `tauri::generate_handler!` in `src/main.rs`, then call them with `invoke` from React. For example, `invoke("launch_game")` dispatches to `launch_game`, which reuses `game::launch_minecraft`; settings updates call `update_launcher_settings`, which writes the same per-user settings file. Rust errors returned as `Result<_, String>` reject the frontend promise and are shown in the UI.

## Features

- Native desktop UI with dark, light, and system theme options.
- Vanilla Minecraft Java Edition installation and launch from Mojang's official version metadata, with SHA-1 verified/cached game files and required assets. Fabric artifacts without an upstream checksum are reused with a local SHA-1 cache marker.
- MApple closes automatically after Minecraft has started successfully, freeing launcher resources while the game runs.
- Optional Microsoft sign-in with Minecraft ownership verification, or offline username profiles for single-player.
- Signed-in users can choose a local PNG, select the Steve/Alex model, and upload it to their official Minecraft profile using the authenticated Minecraft skin service.
- MApple keeps Minecraft files, mods, and offline skin previews in its own application data folder instead of the standard `.minecraft` directory.
- Minecraft memory recommendations are based on detected system RAM and leave memory available for the operating system.
- Offline profile skin PNGs appear in the launcher preview. When supported for the selected Minecraft version, MApple installs matching Fabric API and RimSkin versions to apply the skin in-game. If either mod does not support that version, MApple launches with Fabric without offline skin support; stale skin-support jars are removed so they cannot block that Minecraft version. Online authentication is unchanged.
- Version selection includes Mojang's releases; Fabric mode filters to supported Minecraft versions and automatically selects a compatible release when needed.
- Choose Vanilla or Fabric on Home or Versions; the selected launch type is saved with MApple settings.
- Saved server entries, Java version detection, and RAM-aware configurable Minecraft heap memory.
- Modrinth mod search and one-click Fabric mod downloads into the active mods folder, including required dependencies and SHA-512 verification; installed mods show compatibility warnings for the selected profile.
- Modrinth Fabric modpack search and installation into separate instance folders, with per-pack overrides, mods, libraries, assets, and launch profiles.
- Settings are stored in the user's application config directory.

## Not yet implemented

Forge, NeoForge, and Quilt modpacks, server status/ping, and connected multiplayer are not implemented yet. Choose Vanilla to launch without Fabric or Fabric to launch with Fabric Loader and installed compatible mods. Offline profile skins are displayed in-game only in Fabric mode; with a selected offline skin, MApple sets up Fabric API and RimSkin automatically. Signed-in skins are uploaded only when explicitly requested and require a Minecraft-owning Microsoft account. First launch downloads the selected game version and its assets to MApple's separate per-user data folder; later launches reuse verified cached files and fetch only missing or changed files. Settings are stored in the per-user configuration folder. Both paths are shown in Settings. A compatible Java runtime must already be installed; MApple checks the version required by the selected Minecraft release and reports a clear error if Java is missing or too old. Minecraft's recommended heap is calculated from detected system RAM and leaves at least 2 GB for the operating system and other apps where possible.

## Contributors

- [Toroosnc](https://github.com/Toroosnc)
- Afilin
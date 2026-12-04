# MApple Launcher

A lightweight Rust desktop launcher prototype for Minecraft Java Edition.

## Build and run

Install the stable Rust toolchain from [rustup.rs](https://rustup.rs), then run:

```sh
cargo build --locked --release
cargo run --locked --release
```

### Windows

Install the stable Rust toolchain and the Visual Studio C++ Build Tools, then run the commands above in PowerShell or a Developer Command Prompt.

### Ubuntu

Install the native GUI build dependencies and Rust:

```sh
sudo apt update
sudo apt install build-essential pkg-config libx11-dev libxkbcommon-dev libwayland-dev \
  libxrandr-dev libxi-dev libxcursor-dev libxinerama-dev libgl1-mesa-dev
```

Then run the build commands above. To launch the app, use a logged-in desktop session with X11 or Wayland.

### Arch Linux

Install the native GUI build dependencies and Rust:

```sh
sudo pacman -Syu --needed base-devel rust cargo pkgconf libx11 libxkbcommon wayland \
  libxrandr libxi libxcursor libxinerama mesa
```

Then run the build commands above from a logged-in desktop session with X11 or Wayland.

GitHub Actions builds and tests the project on Windows, Ubuntu, and Arch Linux for every push and pull request. Download the Windows `mapple-launcher.exe` from GitHub Releases; version tags build and publish it automatically.

## Source layout

- `src/main.rs` starts the desktop app and defines its window icon.
- `src/app.rs` contains launcher state, navigation, and the Home, Versions, Mods, Servers, and Settings pages.
- `src/app/accounts.rs` contains the Accounts page and profile controls.
- `src/auth.rs` handles Microsoft device sign-in and Minecraft ownership checks.
- `src/game.rs` prepares Minecraft files, resolves Java arguments, and launches the game.
- `src/skins.rs` handles local skin selection, official skin upload/preview, and RimSkin setup.
- `src/modrinth.rs` searches/installs mods and required dependencies.
- `src/models.rs` defines shared launcher, account, and launch-event data types.
- `src/settings.rs` loads app-data paths and calculates RAM-based memory settings.
- `src/tests.rs` contains launcher unit tests.

## Microsoft sign-in

Microsoft app registration is a one-time setup step, not a second sign-in method. In **Accounts**, choose **Set up Microsoft in browser**, register an app for personal Microsoft accounts, enable **Authentication → Advanced settings → Allow public client flows**, then paste its Application (client) ID into MApple. If the Microsoft portal reports `AADSTS50058`, sign in again in that browser. **Continue with Microsoft** then starts device-code sign-in and opens Microsoft's code page automatically; use a Microsoft account that owns Minecraft Java Edition. No password or client secret is requested. Access tokens stay in memory and you must sign in again after restarting MApple.

## Features

- Native desktop UI with dark, light, and system theme options.
- Vanilla Minecraft Java Edition installation and launch from Mojang's official version metadata, with SHA-1 verified/cached game files and required assets. Fabric artifacts without an upstream checksum are reused with a local SHA-1 cache marker.
- MApple closes automatically after Minecraft has started successfully, freeing launcher resources while the game runs.
- Optional Microsoft sign-in with Minecraft ownership verification, or offline username profiles for single-player.
- Signed-in users can choose a local PNG, select the Steve/Alex model, and upload it to their official Minecraft profile using the authenticated Minecraft skin service.
- MApple keeps Minecraft files, mods, and offline skin previews in its own application data folder instead of the standard `.minecraft` directory.
- Minecraft memory recommendations are based on detected system RAM and leave memory available for the operating system.
- Offline profile skin PNGs appear in the launcher preview. When an offline profile with a skin is launched, MApple installs a compatible Fabric Loader and RimSkin, which applies the selected skin to the player model and first-person hand. Choose the skin in MApple; RimSkin only renders it in-game and is configured automatically, with no separate in-game import required. Online authentication is unchanged.
- Version selection populated from Mojang's official version manifest.
- Choose Vanilla or Fabric on Home or Versions; the selected launch type is saved with MApple settings.
- Saved server entries, Java version detection, and RAM-aware configurable Minecraft heap memory.
- Modrinth mod search, compatible Fabric file downloads, required dependency downloads, SHA-512 verification, and a basic mods-folder manager.
- Settings are stored in the user's application config directory.

## Not yet implemented

Modpacks, server status/ping, and connected multiplayer are not implemented yet. Choose Vanilla to launch without Fabric or Fabric to launch with Fabric Loader and installed compatible mods. Offline profile skins are displayed in-game only in Fabric mode; with a selected offline skin, MApple sets up Fabric API and RimSkin automatically. Signed-in skins are uploaded only when explicitly requested and require a Minecraft-owning Microsoft account. First launch downloads the selected game version and its assets to MApple's separate per-user data folder; later launches reuse verified cached files and fetch only missing or changed files. Settings are stored in the per-user configuration folder. Both paths are shown in Settings. A compatible Java runtime must already be installed; MApple checks the version required by the selected Minecraft release and reports a clear error if Java is missing or too old. Minecraft's recommended heap is calculated from detected system RAM and leaves at least 2 GB for the operating system and other apps where possible.
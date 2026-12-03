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

GitHub Actions builds and tests the project on Windows, Ubuntu, and Arch Linux for every push and pull request. Build output is placed in `target/release/` (`mapple-launcher.exe` on Windows).

## Microsoft sign-in

MApple uses Microsoft's device-code authentication, then Xbox Live/XSTS and the official Minecraft services to verify Java Edition ownership and fetch the player profile. To enable it, register an app for personal Microsoft accounts in the [Microsoft Entra portal](https://entra.microsoft.com/), enable **Allow public client flows**, and paste its Application (client) ID into **Accounts**. No client secret or password is requested. Access tokens stay in memory and you must sign in again after restarting MApple.

## Features

- Native desktop UI with dark, light, and system theme options.
- Vanilla Minecraft Java Edition installation and launch from Mojang's official version metadata, with SHA-1 verified/cached game files and required assets.
- Optional Microsoft sign-in with Minecraft ownership verification, or offline username profiles for single-player.
- MApple keeps Minecraft files, mods, and offline skin previews in its own application data folder instead of the standard `.minecraft` directory.
- Offline profile skin PNGs can be imported for the launcher avatar preview; vanilla Minecraft does not apply custom skins in offline mode.
- Version selection populated from Mojang's official version manifest.
- Saved server entries, Java version detection, and configurable Minecraft heap memory (800 MB minimum; 2 GB recommended).
- Modrinth mod search, compatible Fabric file downloads, required dependency downloads, SHA-512 verification, and a basic mods-folder manager.
- Settings are stored in the user's application config directory.

## Not yet implemented

Fabric installation, modpacks, server status/ping, connected multiplayer, and applying custom skins to the game are not implemented yet. You can play single-player offline with a local username; authenticated online play requires signing in with a Microsoft account that owns Minecraft Java Edition. First launch downloads the selected vanilla version and its assets to MApple's separate data folder (shown in Settings). A compatible Java runtime must already be installed; MApple checks the version required by the selected Minecraft release and reports a clear error if Java is missing or too old. The memory slider changes Minecraft's heap, not the launcher process's memory use; allocating only 800 MB can make recent Minecraft versions crash.
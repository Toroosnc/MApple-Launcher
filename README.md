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

## Features

- Native desktop UI with dark, light, and system theme options.
- Version selection populated from Mojang's official version manifest.
- Local test profiles, saved server entries, Java detection, and memory settings.
- Modrinth mod search, compatible Fabric file downloads, required dependency downloads, SHA-512 verification, and a basic mods-folder manager.
- Settings are stored in the user's application config directory.

## Not yet implemented

This is an early launcher foundation, not a complete Minecraft launcher. Game installation and launching, Fabric installation, Microsoft authentication, modpacks, server status/ping, and connected multiplayer are not implemented. The Play and Connect controls explain these limits instead of bypassing ownership or authentication. Local profiles are only for testing and cannot access official online play.
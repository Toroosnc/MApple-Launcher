# MApple Launcher

A lightweight Rust desktop launcher prototype for Minecraft Java Edition.

## Run

```sh
cargo run --release
```

## Included

- Native desktop UI with dark, light, and system theme options.
- Version selection populated from Mojang's official version manifest.
- Local test profiles, saved server entries, Java detection, and memory settings.
- Modrinth mod search, compatible Fabric file downloads, required dependency downloads, SHA-512 verification, and a basic mods-folder manager.
- Settings are stored in the user's application config directory.

## Not yet implemented

This is an early launcher foundation, not a complete Minecraft launcher. Game installation and launching, Fabric installation, Microsoft authentication, modpacks, server status/ping, and connected multiplayer are not implemented. The Play and Connect controls explain these limits instead of bypassing ownership or authentication. Local profiles are only for testing and cannot access official online play.
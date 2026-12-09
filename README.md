<div align="center">

<img src="src-tauri/icons/icon.png" alt="Nightreign Dock" width="84" />

# Nightreign Dock

A modpack launcher for ELDEN RING NIGHTREIGN.

[Download](https://github.com/Waldsatte/NightreignDock/releases) · [Issues](https://github.com/Waldsatte/NightreignDock/issues) · [简体中文](README.zh-CN.md)

</div>

Nightreign Dock (NRD) runs each modpack as an isolated instance with its own mods, load order, and save file. Select a pack and launch directly without ever crossing saves between packs.

- **Isolated saves & auto-backup**: Each pack maintains its own save file, leaving your vanilla save untouched. Saves are backed up automatically before launch and after exit, with one-click rollback.
- **Drag-and-drop import**: Drop a modpack folder, `.zip` archive, or `.nrpack` file onto the window to import.
- **Mod management**: Enable, disable, reorder, or add new mods to any existing pack from the Mods page.
- **Co-op fingerprint check**: A 5-part fingerprint covers the game build, Mod Engine 3, mod contents, DLLs, and co-op settings—compare with teammates before joining to pinpoint any mismatch.
- **Seamless Co-op tuning**: Adjust enemy health, damage, and other multipliers directly on the Co-op Settings page.
- **Pack export & sharing**: Export a configured pack as `.nrpack` so teammates import the exact same contents and load order.
- **One-click Mod Engine 3**: Install and update Mod Engine 3 directly from its official GitHub Releases on the Update page.

The interface is currently available in Simplified Chinese only.

## Download & Install

Download `NightreignDock-Setup-x.y.z.exe` from [Releases](https://github.com/Waldsatte/NightreignDock/releases) and run the installer.

- **Requirements**: Windows 10 / 11 (64-bit) and a Steam copy of ELDEN RING NIGHTREIGN.
- **Per-user install**: Installs for the current user with no administrator privileges required.
- **Safe uninstall**: Uninstalling removes only the application. Your pack library, saves, and settings remain intact and are automatically restored on reinstall.

## Boundaries

- Never modifies the game installation directory or writes to the vanilla save (`NR0000.sl2`).
- Launches every pack in offline mode without connecting to official online servers.
- Bundles no mods, Mod Engine 3 binaries, or game files—NRD operates strictly on files already on your machine.

## Building from Source

Requires Rust (stable) and WebView2 on Windows.

```powershell
cd src-tauri
cargo build --release
```

Installer scripts are located in `installer/`. Running `installer/build.ps1` builds NRD, packages the installer, and writes the output to `dist/`.

## Credits

- [Mod Engine 3](https://github.com/garyttierney/me3): MIT / Apache-2.0
- Seamless Co-op (NIGHTREIGN): LukeYui
- Source Han Serif, Cormorant Garamond: SIL Open Font License 1.1
- [Lucide](https://lucide.dev) icons: ISC
- [Tauri](https://tauri.app): MIT / Apache-2.0

## Disclaimer

Nightreign Dock is an unofficial third-party tool and is not affiliated with, authorized, or endorsed by FromSoftware or Bandai Namco. ELDEN RING NIGHTREIGN is a trademark of FromSoftware / Bandai Namco.

## License

[MIT](LICENSE)

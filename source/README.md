# TinyMix

A volume slider for every app, in the tray. Rust without the standard library: plain Win32, Core Audio
and GDI+, no dependencies.

- `src/main.rs`: everything. Nothing runs while the panel is closed.
- `res/app.ico`: the icon. `tools/mascot.py` draws it (needs Python with Pillow).
- `build.rs`: puts the icon, name and version into the exe.

## Build

Run `build.cmd`. It needs only Rust with `rust-src`: an installed one, or a portable one in a folder called `rust` next to this app's folder.
The version is in `Cargo.toml` (and `Cargo.lock`). Exit the running TinyMix first.

To try the look with fake apps, put `default = ["demo"]` under `[features]` in `Cargo.toml` for a moment.

## Good to know

- 1.0.1 is 64-bit, because that is what the portable Rust builds. 1.0.0 was 32-bit.
- "Start with Windows" is the `TinyMix` value in `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
- Opening the exe while it already runs just opens that one.

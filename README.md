# stremio-rune

A native Windows, macOS and Linux client for [Stremio](https://www.stremio.com), built with the
[Rune](https://github.com/anomalyco/rune) UI framework. It uses your Stremio account and add-ons,
and plays through Stremio's own streaming server and mpv, so everything you have in Stremio
works here. The UI is a dark, cinematic one in plain Rust, at 120 Hz.

> **Alpha.** It works day to day on Windows 11, but expect rough edges. The macOS port is newer.

## Features

- **Your account:** sign in with your Stremio account, or reuse the session of the installed
  Stremio app. Your add-ons, library and Continue Watching come from Stremio's servers, and
  watch progress is written back, so it stays in sync with the official apps.
- **Home:** a hero carousel, then Up Next and each add-on catalog as a row you can page left
  and right; more titles load as you go.
- **Browse and search:** Movies and Shows per catalog; search across every add-on that
  supports it.
- **Titles:** seasons and episodes, and streams from all your add-ons in a side sheet.
- **Player:** mpv renders on the GPU straight into the app (hardware decoding, HDR tone
  mapping, mpv's scalers, subtitles), with no copy through the CPU: into shared Direct3D
  textures on Windows, IOSurfaces on macOS. Controls float over the
  video and hide with the cursor when you're idle. Includes audio track and subtitle choice
  (embedded or from add-ons), a quality switch between the title's streams at the current
  position, volume, and fullscreen.
- **Add-ons:** see installed add-ons, install from a URL or the community list, configure,
  and uninstall.
- **Settings:** player defaults (languages, subtitle style, seek step, hardware decoding)
  and Stremio's streaming-server options.
- **Lean:** images are fetched at the size they're shown and kept within a memory budget,
  and the app draws nothing while idle in the background.

## Requirements

- Windows 10 or 11 with a Direct3D 12 GPU, or macOS 13 or later, or Linux with Wayland or X11
  and Vulkan/OpenGL.
- [Stremio](https://www.stremio.com/downloads) installed (on macOS, Stremio 5 in
  `/Applications`). The app uses the `libmpv` and the streaming server
  that Stremio ships. It starts the streaming server itself when Stremio isn't running, and
  stops it again on exit. `MPV_LIB` points it at another libmpv.
  On Linux, libmpv is the system one (`mpv`, `libmpv.so.2`; `MPV_LIB` to override) and the
  streaming server is found in `~/.config/stremio-enhanced/streamingserver` (Stremio Enhanced),
  `~/.config/stremio/server`, or a `stremio-service` install; `STREMIO_SERVER_DIR` points at
  another folder with `server.js` (or `server.js.js`). It runs under Node (`node` in `PATH`,
  mise, or `NODE=/path/to/node`).
- A Stremio account.

## Build

Windows:

```sh
cargo build --release
target\release\stremio-rune.exe
```

macOS:

```sh
scripts/bundle-macos.sh
open "target/release/Stremio Rune.app"
```

The script builds a release binary and wraps it as `Stremio Rune.app` (icon, Info.plist,
ad-hoc signature); copy it to `/Applications` to keep it. `cargo run --release` works too.

Linux (Arch/Omarchy):

```sh
# Once: a sibling checkout of the patched Rune (prodBirdy/rune, branch stremio-win-import)
# with packaging/arch/rune-linux-fullscreen.patch applied, at ../rune.
cargo build --release
./target/release/stremio-rune
```

`packaging/arch/` has a PKGBUILD, desktop entry, icon and `make-source.sh` (see its README) to
build `stremio-rune-0.2.9-1-x86_64.pkg.tar.zst` for `pacman -U`, or install the same files per
user under `~/.local`.

Windows installer: `installer\build.ps1` builds `target\release\stremio-rune-setup.exe`, a
per-user install (no admin) into `%LOCALAPPDATA%\Programs\stremio-rune`, with a Start-menu
shortcut, an "Apps" entry and an uninstaller.

Needs a current stable Rust (edition 2024). Video playback on Windows needs a Windows import
path for Rune's `NativeSurface`; until that lands upstream, `Cargo.toml` patches Rune with the
branch that adds it. macOS uses Rune's own IOSurface import.

`STREMIO_RUNE_VIDEOTEST=<video>` opens a window that only plays that file through the GPU path
and writes frame and CPU counters to `stremio-rune-videotest.txt` in the temp folder.

## Status and limits

- Windows: the player, the window frame and fullscreen use Win32 and Direct3D.
- macOS: the window keeps its traffic lights over the app's title strip, and fullscreen is
  macOS's own (F11, `f` or the green button). Signing in reuses the Stremio app's session when
  it finds one in Stremio's WebKit storage.
- HDR is tone-mapped by mpv, which looks slightly different from mpv's own window output.
- Linux: Rune has no Linux zero-copy video import (only shared D3D textures on Windows and
  IOSurfaces on macOS), so mpv renders each frame with its software renderer to a CPU buffer
  (`bgr0`, then BGRA) that Rune uploads as a `NativeSurface`. Hardware decoding still works
  through `hwdec`; expect more CPU use and fewer frames at 4K. The window keeps the
  compositor's own title bar, PiP is not implemented (minimizing minimizes), and updates open
  the GitHub release page instead of installing in place.
- Not affiliated with or endorsed by Stremio. "Stremio" is a trademark of its owners.

## License

MIT, see [LICENSE](LICENSE).

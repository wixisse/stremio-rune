# Arch / Omarchy packaging

The Linux port needs two checkouts side by side:

- `~/Projects/stremio-rune` (this repository, with the Linux port)
- `~/Projects/rune` (`prodBirdy/rune` branch `stremio-win-import`, plus a small
  `WindowHandle::set_fullscreen` method added for Linux)

`Cargo.toml` patches `rune` to `../rune/crates/rune`. To build a package:

```sh
./make-source.sh      # writes stremio-rune-0.2.9-linux.tar.gz (both trees, no target/.git)
makepkg -f            # builds stremio-rune-0.2.9-1-x86_64.pkg.tar.zst
sudo pacman -U stremio-rune-0.2.9-1-x86_64.pkg.tar.zst
```

Without root, the same files can be installed per-user: the binary to `~/.local/bin`,
`stremio-rune.desktop` to `~/.local/share/applications`, and `stremio-rune.png` to
`~/.local/share/icons/hicolor/256x256/apps`.

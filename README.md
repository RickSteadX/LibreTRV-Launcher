<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/lockup-on-dark.svg">
    <img src="assets/brand/lockup-on-light.svg" alt="LibreTRV" width="460">
  </picture>
</p>

# LibreTRV-Launcher

The launcher for [LibreTRV](https://github.com/RickSteadX/LibreTRV) servers. It installs the game, signs you in and starts it.

It is a beta version, for Windows and Linux. Not affiliated with or endorsed by Gamigo or Trion Worlds.

## Get it

1. Download the launcher from the [releases](https://github.com/RickSteadX/LibreTRV-Launcher/releases): `LibreTRV-Launcher.exe` for Windows, or `LibreTRV-Launcher-linux-x86_64.tar.gz` for Linux, which you unpack where it is to stay
2. Press Install
3. Sign in and press Play

## Features

- **Separate install:** never touches Glyph or Steam
- **Checked files:** every download is verified, and damaged files can be repaired
- **Automatic updates:** signed, for the launcher itself and for the client of a server that hands one out
- **Several accounts:** play them side by side
- **Mods:** install, update, share and switch between profiles
- **Live news:** players online, events and contest winners
- **Screenshots:** view, copy and delete them
- **Account page:** password, email and 2FA
- **Servers:** find one in the list by name, tag, region or players, each with its own game and accounts
- **Network account:** one account for every server that takes it
- **Themes:** dark, light and seasonal
- **10 languages**
- **Private:** your password is never saved

## On Linux

It does the same as on Windows, but it places no windows: neither its own where it was, nor those of several games beside each other. Wayland lets no program do that. Mod files are added with the button there, since they cannot be dropped on the window under Wayland.

- **The game:** servers have to name a client that runs on Linux, such as OpenTRV. The original game is for Windows, and the launcher does not start it here
- **Staying signed in:** takes a password store with the Secret Service, such as GNOME Keyring or KWallet. Without one you type the password at each start
- **Where things are:** the game and the settings in `~/.local/share/libretrv-launcher`, the menu's entry in `~/.local/share/applications`. "Remove the launcher" in that entry's own menu removes all of it, and so does `LibreTRV-Launcher --uninstall`. It asks first, for which `zenity` or `kdialog` has to be there

## Building

```
cargo build --release
```

Written in Rust with [iced](https://iced.rs).

- [Running a server for it](docs/server.md): `launcher.json`, files, banned mods and web links
- [Building and releasing](docs/building.md): server address, what Linux needs, update key and languages

## Licence

Made from the [New Dawn launcher](https://github.com/AallynReed/NewDawn-Launcher) by Aallyn.

[AGPL-3.0-or-later](LICENSE). The fonts in `assets/fonts` are under the SIL Open Font License 1.1.

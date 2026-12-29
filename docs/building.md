# Building and releasing

## Building

```
cargo build --release
```

On Windows that takes Visual Studio's build tools, on Linux a C compiler (`gcc` or `clang`) and nothing else: the libraries of Wayland, X11 and D-Bus are looked for when the launcher runs, and every desktop has them. On X11 that includes `libxkbcommon-x11`. The program needs a glibc at least as new as the one that it was built with, so releases are built on an old Ubuntu.

What differs between the systems is in `src/pc`: `windows.rs` and `unix.rs` answer the same questions, and nothing else asks which system it is. macOS would take `unix.rs`, but nobody has built or tried it there.

Set `LIBRETRV_SERVER` first to build one that opens with your server. Pushing a tag named after the version in `src/main.rs` builds and publishes a release with the repository variable of the same name.

`LIBRETRV_UPDATE_KEY` is the public key of its updates, a raw Ed25519 key as hex. Without it the launcher does not update itself. The `signature` in `builds/launcher.json` is the hex of the signature over the first of these lines, and that in `builds/launcher-linux-x86_64.json` over the second, without a line end:

```
LibreTRV-Launcher <version> <size> <SHA-256>
LibreTRV-Launcher-linux-x86_64 <version> <size> <SHA-256>
```

Both are about the program itself, so for Linux about the one in the archive. There the launcher replaces its own file where the player put it. Where it may not, as in a folder of the system, it says that there is a newer one.

## Languages

`src/texts` has one file for each language, `key = text` under the `[part]` of the window that shows it. Forms for one and for many are parted by `|`, and `^` in Thai is where a line may break. `cargo test` fails when a language lacks a text, has one too many, or fills in something else than the English one.

The texts under `[unix]` at the end stand in the place of others on Linux, named with their part: `view.as_windows`. A text that names Windows or a part of it needs one there.

## Tests

`cargo test` with a folder in `TRV_PICTURES` draws the window there in every language. On Linux the tests need no screen, and keep sign-ins in memory; with `TRV_SECRETS=1` they ask the Secret Service of the session.

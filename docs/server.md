# Running a server for the launcher

## Which server it opens

The first of these that is there:

1. `server.txt` beside the program, holding the server's address
2. The address that the program was built with (`LIBRETRV_SERVER`)
3. The address typed at the first start

Every address has to be `https://`, except on your own PC.

## What the server gives

| Request | Answer |
|---|---|
| `GET <server>/launcher.json` | The server's name, its login and game addresses, its game build, and where the files, banner and notice are. The banner is a picture, or a JSON list of up to 10 picture addresses that take turns. An optional `theme` is one of `winter`, `spring`, `summer`, `autumn`, `renewus`, `lunar`, `hearts`, `qubeslick`, `bunfest`, `splendid`, `sunfest`, `shadowseve`, `turkeytopia` and `snowfest`; without it the launcher takes the season of the year |
| `POST <login>/launcher/signin` | The game's ticket for a login name and password, and a token when the sign-in is kept |
| `POST <login>/launcher/register` | Makes an account from `login`, `password` and, for an invite, `code`, and answers `{"waits": false}`, or `true` when an admin has to let it in first. It is used only when `launcher.json` has a `make_account`: `"open"`, or `"invite"` when it takes a code. A refusal has `error`, a sentence, `field`, which is `login`, `password` or `code`, and may have a `why` that the launcher knows in every language: `username-rule`, `username-taken`, `password-length` or `wrong-code` |
| `POST <login>/launcher/resume` | A new ticket for that token |
| `POST <login>/launcher/signout` | Forgets the token |
| `POST <login>/launcher/account/open` | Opens the account page for a login name, password and code. The other addresses under `/launcher/account` take what it gives, and are used only when `launcher.json` has `"account": true` |
| `GET <files>/builds/<build>.json` | The build's files: path, size and SHA-256 |
| `GET <files>/builds/launcher.json` | Optional: the newest launcher for Windows as a list of one file, its version as the build, with a `signature` |
| `GET <files>/builds/launcher-linux-x86_64.json` | Optional: the same for Linux. Its `signature` is over [a line of its own](building.md) |
| `GET <files>/objects/<first 2 digits>/<SHA-256>` | One file; it takes ranges, so a stopped download goes on where it was |
| `GET <files>/objects/<first 2 digits>/<SHA-256>.packed` | The same file compressed with gzip, asked for when the build's list gives its size as `packed`. Without it the launcher takes the file itself |

LibreTRV's `trvd` answers the first four. The host of the files is a plain web server with these files on it; [New Dawn](https://github.com/AallynReed)'s `trv-cdn` makes them. A player can name another such host for the game's files in the launcher's settings; it needs the list of the server's build. The launcher's own updates still come from the server's `files` alone.

An optional `client` in `launcher.json` is the program of the game's folder that starts the game, by its name on Windows: `"client": "opentrv.exe"`. Without it the launcher starts `Trove_x64.exe`. On Linux it starts the same name without `.exe`, `opentrv`, from the game's folder or else from beside the launcher's own program. So a server with players on both hands out both files, or a client [of its own](#a-client-of-its-own), and one without a `client` cannot be played on from Linux, which the launcher says. The arguments are the same on both: pairs of `-C` and a setting, such as `[Auth] ServerAddress = https://login.example.org`.

An optional `api` in `launcher.json` is the `https://` address that `/api/v1/` of the server's public API follows: `"api": "https://trv.example.org"`. Without it there is no Home tab.

An optional `discord_app` in `launcher.json` is the id of a Discord application, as text: `"discord_app": "123456789012345678"`. Discord shows that application's name and picture beside the status.

An optional `version` in `launcher.json` is the version of the server itself, as text of up to 40 letters, digits, `-`, `_`, `.` and `+`: `"version": "0.1.0+cfb31f70"`. The launcher shows it above the game build.

An optional `next_build` in `launcher.json` is the build that the server moves to, as text: `"next_build": "LIVE-2"`. Its list has to be on the host of the files already.

`launcher.json` can name mods that nobody may play with, at most 2000, in a file of up to 1 MiB:

```json
"banned_mods": [
  { "name": "Bright Hat", "why": "It hides other players.", "sha256": "<64 hex digits>" },
  { "name": "Any health bar", "path": "ui/hud.swf" },
  { "name": "Some mod", "mod": "owner/name" }
]
```

`name` is what the player reads, and `why` may be left out. At least one of the others is needed, and all that are there have to fit: `sha256` is of a file inside a mod or of the whole mod file, `path` is the file that it replaces, whole and in any case, and `mod` is an id on the Mods hub, known by the SHA-256 of its versions there. With both `sha256` and `path`, one file has to fit both. A `mod` rule needs the Mods hub's answer; the other two work without it. An entry that cannot be read is left out and logged.

## A client of its own

A server can hand out its client apart from the game, from an address of its own, and update it without a new build of the game. `launcher.json` then has all three of these:

```json
"client": "opentrv.exe",
"client_files": "https://trv.example.org/client",
"client_key": "<64 hex digits>"
```

`client_key` is the Ed25519 public key of whoever makes the client. The launcher takes only what is signed with it, so whoever holds only the host of the files cannot hand out a program of their own.

| Request | Answer |
|---|---|
| `GET <client_files>/client-windows-x86_64.json` | The newest client for Windows |
| `GET <client_files>/client-linux-x86_64.json` | The newest client for Linux |
| `GET <client_files>/objects/<first 2 digits>/<SHA-256>` | One file, and with `.packed` its copy, as the game's |

```json
{
  "version": "2026.12.29",
  "files": [
    { "path": "TERMS.txt", "size": 812, "sha256": "<64 hex digits>" },
    { "path": "opentrv.exe", "size": 52900000, "sha256": "<64 hex digits>", "packed": 21400000 }
  ],
  "signature": "<128 hex digits>"
}
```

The version is numbers with dots, and the higher one is the newer: a second release on one day is `2026.12.29.2`. The launcher never goes back to an older one, so a bad release is mended by a newer one. The paths are like those of the game's files, and no two may differ in case alone.

The signature is over this text in UTF-8, every line with a line end, the files sorted by the bytes of their path. The system is `windows-x86_64` or `linux-x86_64`:

```
LibreTRV-client <system> <version>
<size> <SHA-256> <path>
```

The launcher keeps the client in its own folder and starts it with the game's folder as the current one. The game's files come from `files` as before; without that the player names a folder with the game. When the host cannot be asked, or offers something that is not signed with the key, the player goes on with the version that is installed. A game that runs keeps its version while a newer one is fetched beside it.

## Links for web pages

The installed launcher opens `libretrv:` links, for this user alone, and stops when it is removed. There are two, of at most 2000 characters:

```
libretrv:pack/<owner>/<name>
libretrv:mods/<code>
```

The first is a modpack on the Mods hub. `<code>` is what a share code has after `TRV-MODS-1:`, with `-` for `+`, `_` for `/` and no `=` at the end; longer codes have to be pasted. Names are 1 to 64 letters, digits, `-`, `_` and `.`, and do not start with a dot. A link cannot name a file or a web address, start the game or sign in. The mods go to the shared ones.

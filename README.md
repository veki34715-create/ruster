# Ruster

Every installed game. One fast index.

Ruster is an open-source game launcher written in Rust. It scans the game libraries already on your disk, presents them in a single dashboard, and launches each game's executable directly. Ruster never starts Steam, Epic Games Launcher, or GOG Galaxy just to boot a game, and its idle footprint stays small because the core is one compiled binary with no runtime dependencies.

- Repository: <https://github.com/veki34715-create/ruster>
- Build plan and roadmap: [PLAN.md](PLAN.md)

## Features

- **One-click Import libraries.** Ruster scans supported launcher locations plus any folders you add, de-duplicates entries, and builds one normalized index sorted by title.
- **Signal Deck dashboard.** A local web dashboard served by the Rust binary gives you your library, store filters, search, launch state, and import controls. It runs in the optional native window or in your normal browser.
- **Auto-detection.** On import, Ruster looks in these places:
  - **Steam:** Steam library folders and `steamapps/appmanifest_*.acf` manifests.
  - **Epic Games:** Epic Games Launcher manifests (`.item` files) and Heroic's installed-games records.
  - **GOG:** Heroic's installed GOG records, plus GOG games added with **Add folder** (`goggame-*.info` metadata is read automatically).
  - **Any other launcher:** use **Add folder** to point at a folder of games (or a single game folder), and use **Change executable** if the right binary was not detected.
- **Direct launch.** Ruster resolves the executable from your override, the store metadata, or the scanner match, checks that it still exists, and spawns it directly from disk without opening a storefront client. If a launch fails, you get a clear error instead of a silent no-op.
- **Proton direct runtime on Linux.** Windows `.exe` games on Linux are started with a Proton runtime found on disk (for example, one installed in Steam) using `proton run` with a private `STEAM_COMPAT_DATA_PATH` per game. Proton is used only as a runtime; the Steam client is not started.
- **Executable override.** If the detected executable is wrong or missing, pick another one inside the game's install folder. Your choice is saved and survives re-imports.
- **Remove from index without touching files.** Hiding a game removes it from Ruster's index only; nothing on disk is deleted or moved. Hidden entries are tracked in config and can be restored.
- **Native window or browser fallback.** The desktop build opens a native window (WebKitGTK on Linux). If the window cannot be created, or when using the portable build, Ruster opens your default browser. `--no-window` and `--no-open` disable either path.
- **Loopback-only API.** The dashboard and its JSON API are served on `127.0.0.1` only; nothing is exposed to the network.

## Quick start

### Linux release archive

Download a Linux archive from [Releases](https://github.com/veki34715-create/ruster/releases), unpack it, and run one of the two binaries:

```bash
tar -xzf ruster-<version>-linux-<arch>.tar.gz
cd ruster-<version>-linux-<arch>
./ruster          # portable server + browser dashboard
./ruster-desktop  # native desktop window (needs WebKitGTK 4.1 / GTK 3)
```

Both binaries are self-contained: the dashboard HTML, CSS, JavaScript, and font are compiled into the executable, so no extra `web/` folder is needed next to them. `ruster-desktop` is included when the release was built on a machine with `webkit2gtk-4.1` available.

### Build from source

Requirements: a stable Rust toolchain (see `rust-version` in `Cargo.toml`). For the native window you also need GTK 3 and WebKitGTK 4.1 development packages, for example on Debian/Ubuntu:

```bash
sudo apt-get install -y libwebkit2gtk-4.1-dev libgtk-3-dev pkg-config
```

Then:

```bash
cargo build --release
cargo run --release                          # portable: browser dashboard
cargo run --release --features native-window # native desktop window
```

### Command-line options

```text
ruster [OPTIONS]

  -p, --port <PORT>       Local dashboard port (default 3000)
      --data-dir <DIR>    Config and index folder (default: platform config folder)
      --no-window         Do not open the native window
      --no-open           Do not open the default browser
  -h, --help              Show help
  -V, --version           Show the version
```

Environment variables:

- `RUSTER_HOME` — overrides the data folder (same as `--data-dir`).
- `RUSTER_PORT` — default port when `--port` is not passed.
- `STEAM_DIR` / `STEAM_ROOT` — extra Steam library root to include in scans.

## Where your data lives

Ruster stores everything as plain JSON in a single data folder. Default locations:

| Platform | Folder |
| --- | --- |
| Linux | `$XDG_CONFIG_HOME/ruster` or `~/.config/ruster` |
| macOS | `~/Library/Application Support/ruster` |
| Windows | `%APPDATA%\ruster` |

Override with `--data-dir <DIR>` or `RUSTER_HOME`.

- `config.json` — added folders, executable overrides, and hidden game ids.
- `library.json` — the last imported index (games, roots, warnings, import time).
- `compatdata/` — per-game Proton prefixes used when launching Windows games on Linux.

If either JSON file is unreadable, Ruster reports it and starts clean rather than failing to boot. Writes are atomic (temp file plus rename).

### What Add folder expects

**Add folder** accepts either:

- a folder whose immediate child folders are individual games (the usual "games root" layout), or
- a single game's install folder with its executable inside.

Ruster ignores common scaffolding folders such as `redist`, `support`, `engine`, `directx`, and `_commonredist`. For GOG installs, `goggame-*.info` files are recognized and used for the game title and executable. If a game is found but no runnable executable is identified, it appears in the index with an executable chooser; use **Change executable** to point Ruster at the right file inside that game's install folder.

## Scope and limitations

Ruster is honest about what it does and does not do:

- **No DRM or anti-cheat changes.** Ruster launches the files already on disk as your user. It does not bypass, patch, or remove DRM, anti-cheat, or storefront licensing.
- **Proton must already be installed.** Running Windows games on Linux requires a Proton runtime on disk (for example installed through Steam or placed in a standard Steam `compatibilitytools.d` location). Ruster uses it directly and does not download or bundle Proton.
- **Phase 1 auto-detection** covers Steam, Epic Games Launcher, Heroic (Epic and GOG), GOG metadata via Add folder, and manually added folders.
- **Phase 2 stores are planned as first-class integrations:** itch.io, EA App, Ubisoft Connect, Battle.net, Lutris, and Xbox / Game Pass. Today they work only through **Add folder** when they expose a launchable executable inside each game's folder.
- **Release binaries:** only Linux archives are produced right now. There are no Windows or macOS release binaries yet; the code is structured to support them, but they are not shipped or tested as releases.
- **Storefront clients are not managed.** Ruster does not install, update, or sign in to games for you.

## Verification and development

Run the checks from the repository root:

```bash
cargo test                              # unit and integration tests
node --check web/app.js                 # frontend syntax check (Node required for this check only)
bash -n scripts/package-release.sh scripts/check-idle.sh
```

Additional development helpers:

- `scripts/check-idle.sh [PID]` — on Linux, samples a running Ruster process (default: the newest `target/release/ruster`) and prints average and peak RSS, CPU seconds used, idle CPU percentage, and elapsed seconds.
- `scripts/package-release.sh [--no-native]` — builds the release binaries, stages them with `README.md`, `LICENSE`, and the bundled font license, and writes `.tar.gz`, `.zip`, and `SHA256SUMS` under `dist/`.
- `.github/workflows/ci.yml` runs `cargo test --locked`, the frontend syntax check, and a `cargo check --locked --features native-window` job with WebKitGTK and GTK development packages installed.

Performance figures are not hard-coded in this README. Measure idle RSS and CPU on your own machine with `scripts/check-idle.sh`; published release numbers come from that script and are recorded in the release notes.

## License

MIT. See [LICENSE](LICENSE). The bundled font is covered by its own license in `web/assets/` (included as `INTER-LICENSE.txt` in release archives).

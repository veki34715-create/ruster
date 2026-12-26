# Ruster

Every installed game. One fast index.

Ruster is an open-source game launcher written in Rust. It scans the game libraries already on your disk, presents them in a single dashboard, and launches each game's executable directly. Ruster never starts Steam, Epic Games Launcher, or GOG Galaxy just to boot a game, and its idle footprint stays small because the core is one compiled binary with no runtime dependencies.

- Repository: <https://github.com/veki34715-create/ruster>
- Build plan and roadmap: [PLAN.md](PLAN.md)

## Features

- **One-click Import libraries.** Ruster scans supported launcher locations plus any folders you add, de-duplicates entries, and builds one normalized index sorted by title.
- **Signal Deck dashboard.** A local web dashboard served by the Rust binary gives you your library, store filters, search, launch state, and import controls. It runs in the optional native window or in your normal browser.
- **Preview before import.** **Import libraries** scans first and lists every detected library with its store, folder, and game count. Nothing is saved until you confirm; untick any library you want to leave out, then import the rest.
- **Auto-detection.** Ruster looks in these places:
  - **Steam:** Steam library folders and `steamapps/appmanifest_*.acf` manifests.
  - **Epic Games:** Epic Games Launcher manifests (`.item` files) and Heroic's installed-games records.
  - **GOG:** Heroic's installed GOG records, plus GOG games added with **Add folder** (`goggame-*.info` metadata is read automatically).
  - **itch.io:** the itch app install folders (`%APPDATA%\itch\apps`, `~/Library/Application Support/itch/apps`, `~/.config/itch/apps`).
  - **EA App:** each game folder under `EA Games` or `Origin Games` in Program Files.
  - **Ubisoft Connect:** each game folder under `Ubisoft\Ubisoft Game Launcher\games`.
  - **Battle.net:** Blizzard game folders in Program Files that contain `.build.info`, `.product.db`, or `.flavor.info`.
  - **Xbox / Game Pass:** each folder under `XboxGames` (the executable named in `MicrosoftGame.Config` is used when present).
  - **Lutris:** native Linux entries in `~/.config/lutris/games/*.yml` and `~/.local/share/lutris/games/*.yml`. Entries whose executable is not directly runnable (for example Wine-only ones) are skipped and listed as a scan note.
  - **Any other launcher:** use **Add folder** to point at a folder of games (or a single game folder), and use **Change executable** if the right binary was not detected.
- **Direct launch.** Ruster resolves the executable from your override, the store metadata, or the scanner match, checks that it still exists, and spawns it directly from disk without opening a storefront client. If a launch fails, you get a clear error instead of a silent no-op.
- **Proton direct runtime on Linux.** Windows `.exe` games on Linux are started with a Proton runtime found on disk (for example, one installed in Steam) using `proton run` with a private `STEAM_COMPAT_DATA_PATH` per game. Proton is used only as a runtime; the Steam client is not started.
- **Executable override.** If the detected executable is wrong or missing, pick another one inside the game's install folder. Your choice is saved and survives re-imports.
- **Launch options per game.** The options dialog on each game can add extra arguments, environment variables, a different working folder, and (for Proton games) a specific Proton runtime. Values are checked before saving; leave everything empty to use the defaults.
- **Launch history.** When a game Ruster started exits, its exit code and run length are kept and shown under **Recent exits** in the game's options dialog.
- **Rescan.** **Rescan** in the library header re-reads all launcher folders and reports how many games were added, removed or updated, without touching overrides, hidden games or launch options.
- **Large libraries.** Libraries over 120 games draw only the cards in view, so a 5,000-game index scrolls and searches quickly. When two libraries contain the same title, both copies stay in the list with their own paths and a "2 copies" tag.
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

### Windows and macOS builds

The **Release** workflow (`.github/workflows/release.yml`) builds a Windows portable zip plus an Inno Setup installer (`scripts/package-windows.ps1`, `scripts/ruster.iss`) and a universal macOS `Ruster.app` with `.dmg` and `.tar.gz` (`scripts/package-macos.sh`), smoke-tests the engine on each operating system, and attaches the files to the release for the pushed `v*` tag. It can also be run from the Actions tab without a tag to build the files without publishing.

Builds are unsigned unless signing secrets are added to the repository:

- Windows: `WINDOWS_CERTIFICATE_BASE64` and `WINDOWS_CERTIFICATE_PASSWORD` (PFX) sign the executable and installer with `signtool`.
- macOS: `MACOS_CERTIFICATE_P12`, `MACOS_CERTIFICATE_PASSWORD`, and `MACOS_KEYCHAIN_PASSWORD` sign with a Developer ID Application identity; adding `MACOS_NOTARY_APPLE_ID`, `MACOS_NOTARY_PASSWORD`, and `MACOS_NOTARY_TEAM_ID` notarizes the `.dmg`. Without them the app is ad-hoc signed.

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
- **Auto-detection** covers Steam, Epic Games Launcher, Heroic (Epic and GOG), GOG metadata via Add folder, itch.io, EA App, Ubisoft Connect, Battle.net, Xbox / Game Pass, Lutris (native Linux entries), and manually added folders. Detection of EA App, Ubisoft Connect, Battle.net, and Xbox reads the default install folders; games in custom library folders can still be added with **Add folder**.
- **Xbox / Game Pass licensing.** Some Microsoft Store titles check the Store licence service when they start. Ruster starts the executable directly and does not provide that service, so a title that refuses to start outside the Xbox app may need **Change executable** or the Xbox app itself.
- **Release binaries:** Linux archives are attached to [Releases](https://github.com/veki34715-create/ruster/releases). Windows and macOS builds are produced by the `Release` workflow; they are unsigned until the signing secrets above are configured.
- **Storefront clients are not managed.** Ruster does not install, update, or sign in to games for you.

## Verification and development

Run the checks from the repository root:

```bash
cargo test                              # unit and integration tests
node --check web/app.js                 # frontend syntax check (Node required for this check only)
bash -n scripts/package-release.sh scripts/package-macos.sh scripts/check-idle.sh scripts/check-budget.sh
```

Additional development helpers:

- `scripts/check-idle.sh [PID]` — on Linux, samples a running Ruster process (default: the newest `target/release/ruster`) and prints average and peak RSS, CPU seconds used, idle CPU percentage, and elapsed seconds.
- `scripts/check-budget.sh [binary]` — on Linux, builds a 5,000-game folder fixture, imports it into a fresh engine and fails if peak RSS, state request time or idle CPU exceed the ceilings (24 MB, 150 ms, 1%; override with `RUSTER_RSS_BUDGET_MB`, `RUSTER_STATE_BUDGET_MS`, `RUSTER_IDLE_CPU_BUDGET`). Prints the measured values.
- `scripts/package-release.sh [--no-native]` — builds the Linux release binaries, stages them with `README.md`, `LICENSE`, and the bundled font license, and writes `.tar.gz`, `.zip`, and `SHA256SUMS` under `dist/`.
- `scripts/package-windows.ps1 [-SkipInstaller] [-SkipSign]` — on Windows, builds with `native-window`, writes the portable zip, builds the Inno Setup installer when `ISCC.exe` is available, signs when the certificate variables are set, and writes `SHA256SUMS-windows.txt` under `dist/`.
- `scripts/package-macos.sh [--universal]` — on macOS, builds `Ruster.app` (universal when `--universal` is passed), signs it (Developer ID when configured, otherwise ad-hoc), writes the `.dmg` and `.tar.gz`, and records `SHA256SUMS-macos.txt` under `dist/`.
- `.github/workflows/ci.yml` runs `cargo test --locked`, the frontend syntax check, the 5,000-game budget check, and `cargo check --locked --features native-window` on Linux, Windows, and macOS.
- `.github/workflows/release.yml` runs on `v*` tags (or manually) to build and attach Linux, Windows, and macOS files to the GitHub release.

Performance figures are not hard-coded in this README. Measure idle RSS and CPU on your own machine with `scripts/check-idle.sh`; published release numbers come from that script and are recorded in the release notes.

## License

MIT. See [LICENSE](LICENSE). The bundled font is covered by its own license in `web/assets/` (included as `INTER-LICENSE.txt` in release archives).

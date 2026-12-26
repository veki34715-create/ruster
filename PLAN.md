# Ruster — build plan

## Goal and users
Ruster is a fast, low-overhead game launcher for players whose games are spread across several storefronts. It finds installed games, indexes them in one compact dashboard, and starts each game's executable straight from its install folder. It never starts Steam, Epic Games Launcher, GOG Galaxy, or another store client just to boot a game.

Phase 1 is working when a player can press **Import libraries**, review and add games found in their launcher folders, and press **Launch** on a game and see the game process start directly from its install directory. The dashboard must remain useful when no games are found, explain failures plainly, and stay small at idle.

## Scope
In Phase 1:
- Automatic discovery for Steam, Epic Games (Windows manifests and Heroic), GOG (Heroic and `goggame-*.info` folders), and any folder the player adds.
- One-click import, re-scan, game filtering/search/sort, manual executable override, hiding a game from the index without deleting files, and direct launch.
- Launching Windows games on Linux through an installed Proton runtime invoked directly; native binaries run directly on their own platform.
- Signal Deck dashboard in a native Rust window (`wry`) or, when built without the native feature / with `--no-window`, in the local browser.
- Isolated local HTTP API, persisted config/library, error/loading/empty/success states, unit and integration tests, measured idle resource usage, Linux release archive, GitHub `v1.0.0` release.

Not in Phase 1 (planned in later phases, not silently dropped):
- First-class scanners for itch.io, EA App, Ubisoft Connect, Battle.net, Lutris, and Xbox/Game Pass. Any of these can still be imported through **Add game folder** in Phase 1 and launched if an executable is found or chosen manually.
- Windows and macOS installers built and signed on those systems, automatic updates, cloud sync, store accounts, anti-cheat workarounds, or DRM bypass. Ruster launches installed executables only; it does not remove store DRM or anti-cheat requirements.

## Architecture
- **Language/runtime:** Rust 2021, one small synchronous binary. Core dependencies are `serde` and `serde_json` only; no async runtime, no web framework, no database, no frontend build step. Native window is an optional `native-window` feature using `wry` + `tao`.
- **Modules:** `model` (shared types), `store` (config + library persistence), `scan` (Steam, Epic, GOG, folder discovery, executable scoring), `launcher` (direct process spawn + running-process tracking), `runtime` (RSS/CPU readings), `server` (loopback HTTP API and embedded asset serving), `window` (optional native window).
- **Frontend:** hand-written HTML/CSS/JS embedded with `include_str!` under `web/`, following the Signal Deck tokens: `#F4F5F7` canvas, `#14171C` ink, `#0E1116` headings, `#1F6FEB` accent, sans type, 10px radius. No external fonts, CDNs, images, or analytics.
- **Data:** `config.json` (custom folders, executable overrides, hidden game ids) and `library.json` (last imported games and roots). Location: `$RUSTER_HOME` if set, else the platform config directory (`~/.config/ruster` on Linux, `%APPDATA%/ruster` on Windows, `~/Library/Application Support/ruster` on macOS).
- **Game identity:** stable FNV-1a id from store + store app id, or absolute install path for local games. Each game stores title, store, install dir, executable, args, optional Proton requirement, size, and discovery source.
- **API (loopback only):** `GET /api/state`, `POST /api/import`, `POST /api/roots`, `POST /api/launch`, `POST /api/override`, `POST /api/remove`, `GET /api/stats`, plus `GET /healthz`. Mutating requests require a same-origin `Origin` when the header is present; `Host` must be loopback.
- **Launch contract:** resolve executable from override, store metadata, or scanner match; validate it still exists; spawn it with `std::process::Command` and `current_dir` set to the install folder. Never invoke a store client or a store URI. For Windows PE files on Linux, invoke `Proton run <exe>` with `STEAM_COMPAT_DATA_PATH` and `STEAM_COMPAT_CLIENT_INSTALL_PATH`; return a clear error if no Proton runtime is found.
- **Storage/hosting:** no server component beyond the local process. GitHub repo `veki34715-create/ruster` holds source, tag `v1.0.0`, and the Linux archive. Release binaries are built locally and uploaded as release assets.
- **Secrets:** none required at runtime. Publishing uses the existing GitHub connection/Vault token; no secrets enter the repository.

## Risks and assumptions
- Steam manifests do not always name the game executable. The scanner uses a documented scoring heuristic and the UI lets the player replace a wrong pick with **Change executable**.
- Real store libraries are not present in this sandbox. Verification uses a temporary, clearly marked fixture library with real manifests and small executables; a real Windows/Linux game launch is not claimed.
- Linux native-window builds need WebKitGTK development libraries on the build machine and at runtime. The portable server build and browser dashboard remain available if WebKitGTK is missing.
- Assumed license: MIT (recommended earlier; no license answer was given). Assumed release name: `v1.0.0`, with Linux x86_64 artifacts only in this run.
- Assumed default: launcher opens the native window when built with `native-window`, otherwise opens the default browser; `--no-window` and `--no-open` suppress this for tests and preview.

## Phase 1: One-click import and direct launch
Goal: a player can open Ruster, import installed games, and launch one directly from the Signal Deck dashboard.

- [x] Rust crate builds with an embedded Signal Deck dashboard and loopback-only API.
- [x] Steam, Epic, GOG/Heroic, and added-folder scanners produce one normalized library with exec-based overrides and hidden-game handling.
- [x] Direct launcher starts the chosen executable without invoking any store client, tracks running games, and reports actionable errors.
- [x] Dashboard covers loading, empty, error, success, search/filter/sort, import, launch, override, and remove flows at desktop and phone widths.
- [x] Unit/integration tests pass for parsers, scanner, direct launch, override, and API validation.
- [x] Idle resource use is measured on the release server; release archives, tag `v1.0.0`, and push to `main` are done.
- [x] GitHub release `v1.0.0` published with release notes: https://github.com/veki34715-create/ruster/releases/tag/v1.0.0
- [x] Attach `ruster-1.0.0-linux-x86_64.tar.gz` (429,916 bytes, SHA-256 `6e754af2db449991c6e4a79dadab65046c1c155b93a571e3de555679d714b43d`) to the release.
- [x] Attach the extra copies `ruster-1.0.0-linux-x86_64.zip` (431,085 bytes, SHA-256 `c3cab7992e1942de87fb64fac27a1c29c18c9322e25f8ae30872eb905ff5eac1`) and `SHA256SUMS` (195 bytes) from `dist/` to the release. Both archives check out against the uploaded checksum file; the release now carries the tar.gz, the zip and `SHA256SUMS`.
- [x] Push the current `main` (through commit `237a9cb`, Phase 2 and Phase 3) to GitHub `main`. The `v1.0.0` tag still points at commit `496633f`, so the 1.0.0 downloads contain the Phase 1 build only; the later scanners, import preview and launch options are on `main` and not yet in a published release.
- [x] Publish release `v1.1.0` from `main` with the release builds for Linux, Windows and macOS (version bumped to 1.1.0 in `Cargo.toml`, `Cargo.lock`, `package.json`, `web/app.js` and `web/index.html`).
  - Done locally: commit `8457a46` ("Release 1.1.0: bump version and plan the release") has the version bump and an annotated tag `v1.1.0` is on the 1.1.0 commit. Local checks on the final code: `cargo test --locked` 60 passed (57 + 3); `cargo build --release --locked` succeeded and `./target/release/ruster --version` prints `ruster 1.1.0`; `node --check web/app.js` passed; the server reports `version: 1.1.0` in `/api/state`; browser runs at 390x844 and 1280x900 on the 1.1.0 build pass (version label `v1.1.0`, 3 fixture games, search and the game options dialog) with no page or console errors, no horizontal overflow, and no clipped, overlapping or low-contrast elements.
  - Pushed: `main` at `bb0c8f2` and tag `v1.1.0` at `8457a46`. The tag-triggered `Release` run `51898642959` built Linux, Windows and macOS successfully but its publish job failed: the job has no repository checkout, so `gh` had no repo context (`GH_REPO` was missing). Fixed in `.github/workflows/release.yml` (commit `eed3dbe`, pushed to `main`): the publish step now sets `GH_REPO: ${{ github.repository }}`.
  - Published: `Release` workflow run `51900344151` (dispatched from `main` at `eed3dbe`, input `tag: v1.1.0`) completed with every job green: Linux build, Windows build and installer, macOS universal build, and Attach builds to the release. It created the release at https://github.com/veki34715-create/ruster/releases/tag/v1.1.0 with 9 assets: `ruster-1.1.0-linux-x86_64.tar.gz` (1,107,080 bytes), `ruster-1.1.0-linux-x86_64.zip` (1,108,662), `ruster-1.1.0-windows-x86_64.zip` (548,192), `ruster-1.1.0-windows-x86_64-setup.exe` (2,525,811), `ruster-1.1.0-macos-universal.dmg` (1,754,994), `ruster-1.1.0-macos-universal.tar.gz` (1,293,599), and the checksum files `SHA256SUMS`, `SHA256SUMS-macos.txt`, `SHA256SUMS-windows.txt`.
  - Download check: all six archives downloaded from the release and `sha256sum -c` passed for every file against the three uploaded checksum files. The Linux archive contains `ruster`, `ruster-desktop` (1,378,240 bytes), `LICENSE`, `INTER-LICENSE.txt` and `README.md`. The Linux binary requires glibc 2.39 (this build machine has an older glibc, so it only ran on the CI runner, not here); add that to the release notes.
  - Open: the release notes are still the auto-generated "Full Changelog" stub; replacing them with the written 1.1.0 notes through the API was declined in autopilot and needs the owner's approval. The Windows and macOS installers remain unsigned and were not opened on a real machine.

Acceptance: the dashboard opens with zero games and a clear import path; importing a fixture library adds games; pressing Launch starts the game's executable directly and shows a success/running state; a failed or missing executable shows a clear error with a way to choose the executable.

## Phase 2: First-class launcher coverage and installers
Goal: every major storefront has one-tap discovery and players on Windows/macOS get native installers.

- [x] Add itch.io, EA App, Ubisoft Connect, Battle.net, Lutris, and Xbox/Game Pass discovery with fixtures.
  - `src/scan/launchers.rs` scans itch.io install folders, EA/Origin Games, Ubisoft Game Launcher games, Battle.net marker folders (`.build.info`, `.product.db`, `.flavor.info`), `XboxGames` (executable from `MicrosoftGame.Config` when present), and Lutris native Linux YAML entries (Wine-only entries are skipped with a scan note). Six unit tests plus a preview/selective-import server test cover them; an itch.io test game was detected and imported through the live engine.
  - Known limit: EA, Ubisoft, Battle.net and Xbox scanning reads the default install folders; games in custom library folders still need **Add folder**.
- [ ] Add Windows and macOS release builds, installer/signing pipeline, and native-window runtime checks on those platforms.
  - Done: `scripts/package-windows.ps1` + `scripts/ruster.iss` (portable zip, Inno Setup installer, optional Authenticode signing), `scripts/package-macos.sh` (universal `Ruster.app`, `.dmg`, `.tar.gz`, Developer ID signing and notarization when secrets exist), `.github/workflows/release.yml` (builds, smoke-tests the engine in server mode, attaches files to a `v*` release), and the `native-window` compile check on Ubuntu, Windows and macOS in `ci.yml`.
  - Verified on GitHub Actions runs 51892464908 and 51894807242 (build-only dispatches): Linux package + smoke test passed, Windows package (zip + Inno Setup installer) + smoke test passed, macOS universal build (Intel + Apple Silicon app, dmg, tar.gz) passed on run 51894807242, and CI `cargo check --features native-window` passed on all three operating systems.
  - Still open: a signing certificate is not configured, so no signed installer has been produced; the native window has not been launched and a game has not been launched from a Windows or macOS installer.
- [x] Add onboarding preview of detected stores before committing the import.
  - `GET /api/preview` scans without saving and returns each detected library with its store and game count; the import dialog lists them with checkboxes and an `Import N games` button, and `POST /api/import` accepts `selected_roots` so only ticked libraries are committed. Covered by a server test and phone/desktop browser runs (untick a library, confirm, index updates).

Acceptance: each listed launcher is discovered without manual folder entry, and a signed installer launches a real game directly on Windows or macOS. (Discovery and preview are met; installer signing and a real launch on Windows or macOS remain open.)

## Phase 3: Launch depth and large libraries
Goal: Ruster stays quick and correct for large multi-store libraries and advanced launch setups.

- [x] Virtualized game list, incremental rescan, duplicate-title handling, launch arguments and environment profiles.
  - Lists over 120 games render only the rows in view (plus a small buffer) with a fixed row height measured from a hidden sample card; smaller lists keep the plain grid. Window scroll and resize repaint the visible rows.
  - `POST /api/rescan` re-reads the launchers, reports added/removed/updated/unchanged counts, and saves only when something changed; overrides, hidden games, launch profiles and history are untouched. The library header has a Rescan button.
  - Games with the same title in different libraries stay separate (own folder, id and launch path); their cards carry a "N copies" tag so duplicates are visible instead of merged.
  - `GET /api/state` returns per-game profiles and the last 20 exits; `POST /api/profile` validates and saves extra arguments (up to 32), environment variables (up to 30, checked names) and a working folder.
- [x] Per-game launch presets (Proton version, runner arguments, working directory) and process exit history.
  - The game dialog has a Launch options form (extra arguments with quoted values, NAME=value lines, working folder, Proton runtime override) and a Recent exits list with time, outcome and run length. Applies to direct and Proton launches; invalid working folders or Proton paths produce clear errors. Exits are recorded as they happen and kept in config (last 60).
  - Covered by launcher and server tests (profile applied to a real script launch, validation errors, exit recorded with code 0, clear profile) and desktop browser runs (save, clear, history shows "Exited cleanly").
- [x] Automated resource-budget regression check in CI.
  - `scripts/check-budget.sh` builds a 5,000-game fixture, imports it into a fresh engine, and enforces peak RSS <= 24 MB, state request max <= 150 ms and idle CPU <= 1%. Local run: 5000 games indexed, import 3.56 s, peak RSS 11.22 MB, state avg 40.3 ms / max 47.0 ms, idle CPU 0.00%.
  - `.github/workflows/ci.yml` builds the release binary and runs the script. Phone (390) and desktop (1280) browser runs against the 5,000-game fixture passed: first card visible, End key to the last card, options dialog opens, search narrows to 1 of 5000, no console errors, overflow or layout issues.

Acceptance: a 5,000-game fixture imports and filters smoothly within the documented memory/CPU budget.

<img src="assets/Searchlight.png" width="112" alt="Searchlight">

# Searchlight

[![macOS CI](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml/badge.svg)](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml)

A macOS launcher built in Rust with [GPUI](https://github.com/zed-industries/gpui). Open recent apps, jump back into a Codex thread, or start a Claude Code session in a project folder.

[Install with Homebrew](#install-with-homebrew) · [Screenshots](#screenshots) · [Benchmarks](#benchmarks) · [Set up shortcuts](#set-up-searchlight)

![Searchlight with recent apps first, dots next to running apps and Switch selected for ChatGPT](assets/screenshots/launcher.webp)

## Install with Homebrew

**Requires macOS Tahoe 26 or later.** The Homebrew build targets Apple silicon. Searchlight uses AppKit’s Clear glass material with a frosted center and a clear rim. Text switches between black and white over the glass according to the brightness behind it. This effect runs in the macOS compositor without screen recording permission.

```sh
brew tap pandelisz/tap
# Homebrew 7 and later, after reviewing the cask
brew trust --cask pandelisz/tap/searchlight
brew install --cask pandelisz/tap/searchlight
open -a Searchlight
```

[Review the cask](https://github.com/PandelisZ/homebrew-tap/blob/main/Casks/searchlight.rb) before trusting it. Skip the trust command on older Homebrew versions that don’t support it.

The app is ad-hoc signed and has no Apple Developer ID or notarization. macOS may block the downloaded build. You can build locally using the instructions below. See [Releases](https://github.com/PandelisZ/searchlight/releases/latest) for the archive and SHA-256 checksum.

Press **⌥ Space** to show Searchlight, **Tab** to see [running threads](#running-threads), **⌘J** to toggle agent search, or **⌘,** for settings. Turning off agent search hides agent results immediately and stops indexing both sources on the next scan. Your individual source preferences are preserved across toggles and restarts.

## Screenshots

Search for a project name to see related folders and conversations together. In Settings, choose a global shortcut and which sources to include. The app activity above and the Atlas projects and threads below are sample data.

<a href="assets/screenshots/agents.webp"><img src="assets/screenshots/agents.webp" width="49%" alt="Searching for atlas returns a Codex project, two Claude projects and five Codex threads"></a>
<a href="assets/screenshots/settings.webp"><img src="assets/screenshots/settings.webp" width="49%" alt="Settings with shortcut presets, Codex and Claude controls, animation preferences and Spotlight setup instructions"></a>

### Running threads

Press **Tab** to see active Codex and Claude Code threads together, newest activity first. Type a title or project name to filter, or type `codex` or `claude` to narrow the list. Use **↑** and **↓** to choose a thread and **Return** to jump to it. Press **Tab** again to return to your original search. Each view keeps its own query until you dismiss Searchlight.

<img src="assets/screenshots/running-threads.webp" width="660" alt="Running threads on light glass with black text, showing a sample Claude session and two Codex threads">

The list checks local status every two seconds while open. Press **⌘R** for an immediate refresh. **⌘J** and the source switches in Settings apply here too.

- **Codex** uses the latest turn status in the local `thread_history_N.sqlite` database. Searchlight skips archived threads, subagents, finished turns and unfinished records with no activity for two hours.
- **Claude Code** requires a local Claude Desktop session with a running status or a matching busy process in `~/.claude/sessions`. The link uses the desktop session ID to reopen that conversation. Sessions without a desktop ID or live status, including standalone terminal sessions, are omitted.

## Benchmarks

Across 10,000 searches, the median time to rank a query was **0.125 ms**. Searchlight builds and refreshes its index in the background. The first scan in a new process took **14.98 ms**, with a median of **1.524 ms** for subsequent full scans.

Measured on an Apple M5 Pro running macOS 27.2.1 with the v0.2.2 release build. The local index held 342 entries across 45 apps, 44 Codex projects and folders, 229 Codex threads and 24 Claude folders.

| Operation | Samples | Median | 95th percentile |
|---|---:|---:|---:|
| Rank a query in memory | 10,000 | 0.125 ms | 0.160 ms |
| Scan applications | 40 | 0.094 ms | 0.154 ms |
| Scan applications and Codex | 40 | 1.025 ms | 1.628 ms |
| Scan applications and Claude | 40 | 0.467 ms | 0.735 ms |
| Refresh the full index | 40 | 1.524 ms | 2.129 ms |
| Read 45 cached app icons | 40 | 0.467 ms | 0.655 ms |
| Export 45 native icons as PNGs | 20 | 34.784 ms | 39.620 ms |

The [benchmark](src/catalog.rs) cycles through ten queries covering prefixes, fuzzy matches, filters and misses. It times ranking, scanning and icon work separately. Window startup, scheduling, rendering and app launches are excluded. System caches were left intact.

To benchmark your own catalog, run this from the repository root. The test reads local app and project metadata and may populate Searchlight’s icon cache.

```sh
cargo test --release --locked local_search_latency -- --ignored --nocapture
```

## Verify the download

The ZIP has a detached OpenPGP signature from the maintainer. Verify the signing key fingerprint `1A19696C8E36DD255436C9258F74F81E4A18C01A` against the [maintainer’s public GitHub keys](https://github.com/PandelisZ.gpg). With the verified key in your GPG keyring, download the ZIP, checksum and signature into the same folder and run

```sh
shasum -a 256 -c Searchlight-0.3.0-arm64.zip.sha256
gpg --verify Searchlight-0.3.0-arm64.zip.asc Searchlight-0.3.0-arm64.zip
```

## Build locally

Install Xcode 26 or newer with the macOS 26 SDK or later, and current stable Rust. From the repository root run

```sh
scripts/package.sh
open target/dist/Searchlight.app
```

For development use `cargo run --release --locked`. To sign with your own installed Developer ID, set `SIGNING_IDENTITY` when running the packaging script. Notarization is a separate step.

## Using Searchlight

Option-Space toggles the panel. Type to filter, use ↑ and ↓ to select, Return or click to open, Escape to dismiss, Command-R to rescan and Command-Q to quit. If another app owns the selected shortcut, the launcher exits when dismissed.

With an empty query, Searchlight shows your five most recent apps first, followed by other running apps and then the rest of the catalog in alphabetical order. A dot marks each running app. Press Return to switch to it. Start typing to rank results by match quality. Clicking outside dismisses the panel and clears the query.

Searchlight tracks app switches in memory. On startup it uses the frontmost app and launch times to seed the list. It includes running and recent apps outside `/Applications` without scanning their parent folders. Quitting Searchlight clears the history.

Use ⌥⌫ to delete the previous word and ⌘⌫ to delete back to the start. With the cursor at the end, ⌘⌫ clears the search. Move by word with ⌥← or ⌥→, or jump to either end with ⌘← or ⌘→. Hold Shift to extend the selection. Double-click a word to select it or triple-click to select the whole query. Use ⌘Z to undo and ⇧⌘Z to redo.

Searchlight builds its index in the background at startup and refreshes it every 30 seconds while running, even when hidden. Opening the panel uses the in-memory index. Press ⌘R to request an immediate background refresh. It skips hidden folders and stops at each application bundle. Search runs in memory. Native icons are cached in ~/Library/Caches/dev.searchlight.launcher and can be cleared while the launcher is closed.

Run `cargo test` to check ranking and discovery. The text editor in src/input.rs is adapted from the GPUI input example under LICENSE-GPUI.

## Projects and threads

An empty query shows applications. Type a title or project name to search all sources. Start with `codex`, `claude`, `project`, `thread` or `app` followed by a space to restrict the results. For example, `thread searchlight` finds matching thread titles and project labels.

Searchlight reads the local ~/.codex/state_N.sqlite database in read-only mode for project names, working folders and unarchived thread titles. Codex links use the Mac's registered codex:// handler. Project links start a new composer in that project. Thread links open the existing conversation.

Claude Code folders come from ~/.claude.json project keys and Claude Desktop session metadata. Opening a folder starts a Claude Code composer in Claude Desktop, which may ask for folder confirmation. Cloud-only Claude projects are outside this local index. No transcript search or remote sync is performed. Names and paths stay in memory. These local formats can change with desktop updates.

## Set up Searchlight

1. Open Searchlight.app and press ⌘, or click Settings. The default shortcut is ⌥ Space. It works while Searchlight is running.
2. To use ⌘ Space, click **Spotlight shortcuts**. If macOS opens only Keyboard, choose Keyboard Shortcuts → Spotlight. Disable “Show Spotlight search” or assign it a different shortcut.
3. Return to Searchlight and select ⌘ Space. If another app already uses it, change that binding or choose a different preset. To undo the change, choose ⌥ Space here first and restore Spotlight’s binding in macOS.
4. Turn Codex, Claude Code or animation on or off as desired. Settings save locally in ~/Library/Application Support/Searchlight/settings.json. Tab and arrow keys select controls, Return activates them, and Escape returns to search.
5. Optionally add the app to System Settings → General → Login Items & Extensions → Open at Login. Keep the app in a stable location if you do this.

See the [UX audit](AUDIT.md) and [release benchmarks](#benchmarks).

To regenerate the bundled AppIcon.icns and Assets.car from the original artwork and Icon Composer configuration, run `scripts/icon.sh` with Xcode 26 or later.

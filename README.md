<img src="assets/Searchlight.png" width="112" alt="Searchlight">

# Searchlight

[![macOS CI](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml/badge.svg)](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml)

A fast macOS launcher built in Rust with [GPUI](https://github.com/zed-industries/gpui). Search applications, jump to local Codex threads, and open project folders in Claude Code.

## Install with Homebrew

**Requires macOS Tahoe 26 or later.** The Homebrew build targets Apple silicon. Searchlight uses AppKit’s Clear glass material with a frosted center and a clear rim and follows the system light or dark appearance.

```sh
brew tap pandelisz/tap
# Homebrew 7 and later, after reviewing the cask
brew trust --cask pandelisz/tap/searchlight
brew install --cask pandelisz/tap/searchlight
open -a Searchlight
```

[Review the cask](https://github.com/PandelisZ/homebrew-tap/blob/main/Casks/searchlight.rb) before trusting it. Skip the trust command on older Homebrew versions that don’t support it.

The app is ad-hoc signed and has no Apple Developer ID or notarization. macOS may block the downloaded build. You can build locally using the instructions below. See [Releases](https://github.com/PandelisZ/searchlight/releases/latest) for the archive and SHA-256 checksum.

Press **⌥ Space** to show Searchlight, **⌘J** to toggle agent search, or **⌘,** for settings. Turning off agent search hides agent results immediately and stops indexing both sources on the next scan. Your individual source preferences are preserved across toggles and restarts.

## Verify the download

The ZIP has a detached OpenPGP signature from the maintainer. Verify the signing key fingerprint `1A19696C8E36DD255436C9258F74F81E4A18C01A` against the [maintainer’s public GitHub keys](https://github.com/PandelisZ.gpg). With the verified key in your GPG keyring, download the ZIP, checksum and signature into the same folder and run

```sh
shasum -a 256 -c Searchlight-0.2.2-arm64.zip.sha256
gpg --verify Searchlight-0.2.2-arm64.zip.asc Searchlight-0.2.2-arm64.zip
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

See [UX audit and release benchmarks](AUDIT.md).

Clicking outside Searchlight dismisses the panel and clears the query. Up to five recent applications appear first when the query is empty. The list starts with running apps by launch time, tracks app switches in memory, and resets on quit.

To regenerate the bundled AppIcon.icns and Assets.car from the original artwork and Icon Composer configuration, run `scripts/icon.sh` with Xcode 26 or later.

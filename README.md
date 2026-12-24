<img src="assets/Searchlight.png" width="112" alt="Searchlight">

# Searchlight

[![macOS CI](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml/badge.svg)](https://github.com/PandelisZ/searchlight/actions/workflows/ci.yml)

A macOS launcher built in Rust with [GPUI](https://github.com/zed-industries/gpui). Open recent apps, jump into Codex and Claude Code threads, and find files and artifacts from past conversations.

[Website and download](https://pandelisz.github.io/searchlight/) · [Changelog](https://pandelisz.github.io/searchlight/changelog/) · [Install with Homebrew](#install-with-homebrew) · [Screenshots](#screenshots) · [Find files](#find-files-and-artifacts) · [Benchmarks](#benchmarks) · [Set up shortcuts](#set-up-searchlight)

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

Starting with v0.6.1, Searchlight is signed with the Developer ID of L6 Software LTD and notarized by Apple. The notarization ticket is attached to the app. See [Releases](https://github.com/PandelisZ/searchlight/releases/latest) for the archive and SHA-256 checksum.

### Keeping Searchlight up to date

**On 0.6.1 or earlier?** Quit Searchlight and upgrade once with `brew upgrade --cask pandelisz/tap/searchlight`, or replace the app with the [latest download](https://github.com/PandelisZ/searchlight/releases/latest). Open Searchlight again.

From 0.7.0, both installations check for stable releases daily and download verified updates in the background. Quit Searchlight to finish installing, or choose **Check for Updates…** in the menu bar to install and relaunch right away. To update manually, turn off **Automatic updates** in Settings (⌘,). **Check now** remains available.

[Sparkle](https://sparkle-project.org/) verifies signatures on the [update feed](https://github.com/PandelisZ/searchlight/releases/latest/download/appcast.xml) and ZIP. Update checks contact GitHub and its download servers. Search queries, the local index and agent history stay on your Mac.


Press **⌥ Space** to show Searchlight, **Tab** to see [running threads](#running-threads), **⌘F** to browse files, **⌘J** to toggle agent search, or **⌘,** for settings. Turning off agent search hides agent results immediately and stops indexing both sources on the next scan. Your individual source preferences are preserved across toggles and restarts.

## Screenshots

Search for a project name to see related folders and conversations together. In Settings, choose a global shortcut and which sources to include. The app activity above and the Atlas projects and threads below are sample data.

<a href="assets/screenshots/agents.webp"><img src="assets/screenshots/agents.webp" width="49%" alt="Searching for atlas returns a Codex project, two Claude projects and five Codex threads"></a>
<a href="assets/screenshots/settings.webp"><img src="assets/screenshots/settings.webp" width="49%" alt="Settings with shortcut presets, Codex and Claude controls, Open at login and Spotlight setup instructions"></a>

### Running threads

Press **Tab** to see active Codex and Claude Code threads together, newest activity first. Type a title or project name to filter, or type `codex` or `claude` to narrow the list. Use **↑** and **↓** to choose a thread and **Return** to jump to it. Press **Tab** again to return to your original search. Each view keeps its own query until you dismiss Searchlight.

<img src="assets/screenshots/running-threads.webp" width="660" alt="Running threads on light glass with black text, showing a sample Claude session and two Codex threads">

The list checks local status every two seconds while open. Press **⌘R** for an immediate refresh. **⌘J** and the source switches in Settings apply here too.

- **Codex** uses the latest turn status in the local `thread_history_N.sqlite` database. Searchlight skips archived threads, subagents, finished turns and unfinished records with no activity for two hours.
- **Claude Code** requires a local Claude Desktop session with a running status or a matching busy process in `~/.claude/sessions`. The link uses the desktop session ID to reopen that conversation. Sessions without a desktop ID or live status, including standalone terminal sessions, are omitted.

### Find files and artifacts

Press **⌘F** from the app list to browse recent files and published artifacts. If you remember the conversation, search for its title, select the thread and press **⌘F** to list just its files. This also works on a running thread or a file linked to a thread. **Esc** returns to the previous search.

<img src="assets/screenshots/files.webp" width="700" alt="Sample Atlas project files with the original Codex and Claude thread titles">

Search from the main field or filter within the file list. Combine words from the filename, folder, project, thread title and file contents. Name and metadata matches appear first. **In file** marks matches from inside a file. Use `content` to search just the text.

| Try | What it finds |
|---|---|
| `content waterfrnot` | Files containing “waterfront”, even with a typo |
| `file atlas offline` | A file in the Atlas project containing “offline” |
| `sources png` | Attached images with PNG in their names or paths |
| `file atlas pdf` | PDF references associated with Atlas |
| `artifacts map` | Published Claude artifacts matching “map”. The spelling `artefacts` works too |
| `thread atlas` then **⌘F** | Files in the selected Atlas thread |

**Return** or a click reveals a local file in Finder or opens a published artifact on claude.ai. **⌘Return** opens the original thread if it has a desktop link. A reference can remain after the file has moved or been deleted. Searchlight cannot recover the original contents.

#### Search inside files

With agent search and file history enabled, **Search inside local files** is on by default. Turn it off in Settings to keep searching filenames and thread metadata alone. Press **⌘R** to refresh immediately. Searchlight checks for changes every 30 seconds and reuses tokens for unchanged files.

- Searchlight reads eligible local files referenced in Codex and Claude history, including the local sources of published Claude artifacts. It does not crawl your home directory or download remote artifacts.
- Supported formats include UTF-8 text, Markdown, code, CSV, JSON, selectable PDF text, and text from DOCX, PPTX and XLSX files. Scanned images need OCR and are skipped.
- Match up to eight words in any order. Prefixes start at three characters. Five-character words allow one edit, and nine-character words allow two. Swapping adjacent letters counts as one edit. Searchlight also splits camelCase and snake_case identifiers.
- Only regular files under your home directory qualify. Searchlight skips hidden paths, symlinks, cloud placeholders, Library, common build and dependency folders, and some sensitive filenames. Other private text may be searchable. Text files are limited to 2 MiB and documents to 12 MiB, with up to 120 PDF pages. The index prioritizes recent references, up to 4,096 files and roughly 1.5 million word-to-file associations.
- The separate background worker builds an in-memory inverted index with [fst](https://docs.rs/fst/) and [levenshtein_automata](https://docs.rs/levenshtein_automata/). Queries use the index without opening files. The index is rebuilt on launch and discarded when you disable the feature or quit.

#### What gets indexed

- **Codex** draws from the local state and thread history SQLite databases, including available archived history. It extracts attached paths, completed file changes and local file links from final answers. It also lists generated images stored by thread ID.
- **Claude** uses Claude Desktop session metadata for titles, published artifact links and matching desktop IDs. It checks Claude Code project JSONL logs for attachments, write and edit paths, and tracked file snapshots. CLI-only files may have no desktop link. Cloud-only conversations and unpublished web artifacts are outside the local index.

File history is enabled by default with agent search. Turn off **Files and artifacts in local session history** in Settings to keep project and thread search alone. **⌘J** disables all agent results. The first background scan reads local session records, which may include conversation text. The in-memory index keeps names, paths, thread context, links and, when enabled, words from eligible local files. Searchlight does not index conversation bodies, copy attachments or send your index to a server. Opening an artifact follows its published link.

## Benchmarks

### File contents

On an Apple M5 Pro running macOS 27.2.1, the v0.6.0 release build indexed **738 files** with **30,289 distinct words** across 5,782 catalog rows. Building the content index took **373 ms** after file discovery. An unchanged refresh took **4.06 ms**. System caches were left intact.

| Operation | Samples | Median | 95th percentile |
|---|---:|---:|---:|
| [Content lookup](src/content/tests.rs) with prefixes, typos and multiple words | 1,000 | 0.045 ms | 0.177 ms |

This measures the content lookup and ranking step alone. It excludes the separate metadata search, GPUI scheduling, rendering and opening results.

### Apps and file metadata

With **5,753 entries** including **5,365 file and artifact references**, the median time to rank a query was **0.254 ms** across 10,000 searches. Searchlight makes apps and threads available before the file scan finishes. The first file scan took **1.06 s**. Two cached refreshes took **8.18 ms** and **8.15 ms**.

Measured on an Apple M5 Pro running macOS 27.2.1 with the v0.4.0 release build. The base catalog held 45 apps, 44 Codex projects, 229 Codex threads, 24 Claude projects and 46 Claude threads.

| Operation | Samples | Median | 95th percentile |
|---|---:|---:|---:|
| Rank a query including file history | 10,000 | 0.254 ms | 0.536 ms |
| Rank a query in the base catalog | 10,000 | 0.128 ms | 0.155 ms |
| Scan applications | 40 | 0.087 ms | 0.136 ms |
| Scan applications and Codex | 40 | 0.736 ms | 0.999 ms |
| Scan applications and Claude | 40 | 0.402 ms | 0.584 ms |
| Refresh the base catalog | 40 | 1.115 ms | 1.395 ms |
| Read 45 cached app icons | 40 | 0.411 ms | 0.487 ms |

The [file benchmark](src/projects/files.rs) cycles through ten queries, including file types, providers and mixed keywords. The [base benchmark](src/catalog.rs) runs separately. Both measure ranking in memory. Window startup, rendering and opening results are excluded. System caches were left intact.

```sh
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo test --release --locked local_content -- --ignored --nocapture
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo test --release --locked local_files -- --ignored --nocapture
RUSTFLAGS="--remap-path-prefix=$HOME=/build" cargo test --release --locked local_search_latency -- --ignored --nocapture
```

## Verify the download

The ZIP has a detached OpenPGP signature from the maintainer. Verify the signing key fingerprint `1A19696C8E36DD255436C9258F74F81E4A18C01A` against the [maintainer’s public GitHub keys](https://github.com/PandelisZ.gpg). With the verified key in your GPG keyring, download the ZIP, checksum and signature into the same folder and run

```sh
shasum -a 256 -c Searchlight-0.7.1-arm64.zip.sha256
gpg --verify Searchlight-0.7.1-arm64.zip.asc Searchlight-0.7.1-arm64.zip
```

After installation, run `spctl --assess --type execute --verbose=4 /Applications/Searchlight.app` to check that Gatekeeper accepts the app as `Notarized Developer ID`.

## Build locally

Install Xcode 26 or newer with the macOS 26 SDK or later, and current stable Rust. From the repository root run

```sh
scripts/package.sh
open target/dist/Searchlight.app
```

For development use `cargo run --release --locked`. The packaging script downloads a pinned Sparkle release, verifies its SHA-256 and caches it under `target/`. Cargo and ad-hoc builds skip automatic updates. Forks should set their own feed URL and public key in `Info.plist` and change the release URL in `scripts/appcast.py` before signing.

For distribution, install Homebrew’s `openssl@3` and use the Sparkle signing key for the bundle identifier in Keychain. Keep a secure backup of this key for future releases. To sign the Mac app, install a Developer ID Application certificate with its private key in Keychain. Set `APPLE_TEAM_ID` to the ten-character team ID and `APPLE_ID` to your developer account email. In Terminal run

```sh
xcrun notarytool store-credentials Searchlight --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID"
APPLE_TEAM_ID="$APPLE_TEAM_ID" scripts/notarize.sh
```

Enter the app-specific password at the secure prompt. The release script submits the signed ZIP to Apple, staples the ticket and verifies the repacked archive before signing the final ZIP and `appcast.xml` with Sparkle. Publish both files from `target/dist` with the checksum and detached OpenPGP signature. GitHub Actions checks the public key, update signatures, Apple team and notarization on the published release. Private keys stay in the Mac keychain.

## Using Searchlight

Option-Space toggles the panel. Type to filter, use ↑ and ↓ to select, Return or click to open, Escape to dismiss, Command-R to rescan and Command-Q to quit.

Searchlight runs in the macOS menu bar and stays out of the Dock and ⌘Tab switcher. Click the magnifying glass with a star to **Show Searchlight**, open **Settings…**, **Check for Updates…** or **Quit Searchlight**. If another app owns your shortcut, use the menu to choose a new one in Settings.

With an empty query, Searchlight shows your five most recent apps first, followed by other running apps and then the rest of the catalog in alphabetical order. A dot marks each running app. Press Return to switch to it. Start typing to rank results by match quality. Clicking outside dismisses the panel and clears the query.

Searchlight tracks app switches in memory. On startup it uses the frontmost app and launch times to seed the list. It includes running and recent apps outside the two Applications folders without scanning their parent folders. Quitting Searchlight clears the history.

Use ⌥⌫ to delete the previous word and ⌘⌫ to delete back to the start. With the cursor at the end, ⌘⌫ clears the search. Move by word with ⌥← or ⌥→, or jump to either end with ⌘← or ⌘→. Hold Shift to extend the selection. Double-click a word to select it or triple-click to select the whole query. Use ⌘Z to undo and ⇧⌘Z to redo.

When you open the launcher, Searchlight shows cached results immediately and checks `/Applications` and `~/Applications` in the background for installs, renames and removals. It also checks every 30 seconds, even while hidden. App discovery runs independently of agent history and uses no filesystem event subscriptions. Press ⌘R to request an immediate background refresh. It skips hidden folders and stops at each application bundle. Search runs in memory. Native icons are cached in ~/Library/Caches/dev.searchlight.launcher and can be cleared while the launcher is closed.

Run `cargo test` to check ranking and discovery. The text editor in src/input.rs is adapted from the GPUI input example under LICENSE-GPUI.

## App actions and aliases

Right-click or Control-click an application, select **App actions** in the footer, or press **⌘Return** on the selected app. The menu lets you open or switch to the app, reveal it in Finder, copy its path or set aliases.

1. Choose **Set Alias…** and enter one or more names separated by commas. For example, give Firefox the aliases `ff, browser`.
2. Press **Return** to save. Searching for `ff` or `app browser` puts Firefox first. The app stays searchable by its original name.
3. Choose **Edit Aliases…** to change the names. **Clear all** followed by **Save** removes them. **Esc** cancels the edit.

Aliases are case-insensitive and unique across apps. Leading search filters such as `thread` and `file` are reserved. Names are stored locally by app path in `~/Library/Application Support/Searchlight/aliases.json`. Aliased system apps stay searchable after they quit. On file results, **⌘Return** still opens the linked thread.

## Projects and threads

An empty query shows applications. Type a title or project name to search all sources. Start with `codex`, `claude`, `project`, `thread` or `app` followed by a space to restrict the results. For example, `thread searchlight` finds matching thread titles and project labels.

Searchlight reads the local ~/.codex/state_N.sqlite database in read-only mode for project names, working folders and unarchived thread titles. Codex links use the Mac's registered codex:// handler. Project links start a new composer in that project. Thread links open the existing conversation.

Claude Code folders come from ~/.claude.json project keys and Claude Desktop session metadata. Opening a folder starts a Claude Code composer in Claude Desktop, which may ask for folder confirmation. Cloud-only Claude projects are outside this local index. See [file history](#what-gets-indexed) for the additional local records used to find files. These local formats can change with desktop updates.

## Set up Searchlight

1. Open Searchlight.app and press ⌘, or click Settings. The default shortcut is ⌥ Space. It works while Searchlight is running.
2. To use ⌘ Space, click **Spotlight shortcuts**. If macOS opens only Keyboard, choose Keyboard Shortcuts → Spotlight. Disable “Show Spotlight search” or assign it a different shortcut.
3. Return to Searchlight and select ⌘ Space. If another app already uses it, change that binding or choose a different preset. To undo the change, choose ⌥ Space here first and restore Spotlight’s binding in macOS.
4. Turn Codex, Claude Code, file history or animation on or off as desired. Settings save locally in ~/Library/Application Support/Searchlight/settings.json. Tab and arrow keys select controls, Return activates them, and Escape returns to search.
5. To start Searchlight automatically, turn on **Open at login** in Searchlight Settings. If you see **Allow in macOS**, select it and approve Searchlight in Login Items. Use the signed app bundle for this feature. At login, Searchlight starts in the background. Opening the app manually still shows the launcher.

See the [UX audit](AUDIT.md) and [release benchmarks](#benchmarks).

To regenerate the bundled AppIcon.icns and Assets.car from the original artwork and Icon Composer configuration, run `scripts/icon.sh` with Xcode 26 or later.

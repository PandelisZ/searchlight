# Searchlight UX review and measurements

Reviewed the live launcher and settings on macOS on 13 December 2026.

## Findings and changes

- The previous search bar had no discoverable preferences. The Settings button shows its keyboard shortcut. Command-comma opened the panel and Escape restored the search field in the live check.
- The launcher uses native macOS glass with neutral selection fills, stronger selected text and a visible caret. Settings separate the selected shortcut fill from the keyboard focus outline.
- The 145 ms slide and fade runs on panel changes. Typing and moving between results remain immediate. Settings can disable the transition.
- Background refresh previously returned selection to the first row. Searchlight now restores the selected destination when it still exists.
- The Spotlight link opened the specific shortcut sheet with Show Spotlight search selected as a listed command. No system shortcuts were modified. Keyboard settings provides a fallback.
- GPUI accessibility labels were added to the input, results and controls. Full VoiceOver navigation and shortcut conflict handling across third-party apps still need user testing. Long titles truncate and the four shortcut presets do not offer arbitrary key recording.

## Original benchmark

The table below records the initial UX review. See the [README benchmarks](README.md#benchmarks) for the v0.2.2 measurements and test environment.

Run `cargo test --release local_search_latency -- --ignored --nocapture` to measure the current Mac. The test uses the live local catalog and may populate the icon cache. It measures synchronous work, excluding window startup, scheduling, GPU rendering and launching other apps.

The sample included 45 apps, 44 Codex projects and folders, 229 threads and 24 Claude folders. The first scan in a new process took 15.24 ms with OS caches uncontrolled. Subsequent scans reuse extracted Claude folder names while the file path, size and modification time remain unchanged.

| Operation | Samples | Median | p95 |
|---|---:|---:|---:|
| Rank a query across 342 entries | 10,000 | 0.117 ms | 0.150 ms |
| Scan applications | 40 | 0.095 ms | 0.118 ms |
| Applications and Codex | 40 | 0.830 ms | 1.047 ms |
| Applications and Claude | 40 | 0.389 ms | 0.546 ms |
| Refresh full index | 40 | 1.164 ms | 1.473 ms |
| Read 45 cached icons | 40 | 0.412 ms | 0.516 ms |
| Export 45 native PNGs | 20 | 33.284 ms | 34.059 ms |

The previous full refresh median was 10.884 ms. Caching folder records reduced it by about 89%. Ranking cycles ten queries with short prefixes, fuzzy text, filters and misses. Icon operations are measured separately from indexing.

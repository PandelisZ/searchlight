---
name: searchlight-release
description: Draft, update or publish the Searchlight Mac launcher's website changelog and RSS feed, or prepare and ship a new signed Searchlight version on GitHub, Homebrew and GitHub Pages. Use for Searchlight release notes, product updates, version bumps and release verification.
---

# Searchlight releases

Work from the root of `PandelisZ/searchlight`. Read the current request to distinguish a draft, a website post and a binary release. A changelog post alone leaves the app version, tags, releases and cask untouched. Use existing publication authorization for its stated scope. Keep draft work local.

## Write an update

- Check `git status -sb`, `gh release view --json tagName,publishedAt`, the diff since that tag and any relevant test or benchmark results. For historical posts read that version’s GitHub release. Report only changes the evidence supports. Keep personal paths, session titles and examples from private files out of public notes.
- Edit `site/changelog.json` newest first. Match the existing voice. Lead with what the user can do, include a shortcut or example when helpful, and call out changed defaults, privacy implications and requirements. Use an ISO date and plain text with optional inline backticks. Keep IDs stable on edits.
- Use `version` without the v for a release. For a standalone post use a unique lowercase hyphenated `slug` instead. Both take `date`, `title`, `summary` and optional `changes` as an array of strings. A standalone post appears as soon as the change reaches Pages. Keep unpublished editorial drafts off main.
- Run `scripts/site.sh "$tag"` with the latest public tag for an editorial post or the proposed tag for a release preview. Serve `target/pages` locally. Verify the entry, permalink, RSS item and homepage version link. Production filters version entries against published stable releases. Never edit generated files in target as the source.
- For an authorized website-only post, commit just the intended changes with `git commit -S`, publish through main following the repo’s current workflow, and verify Pages as described below. Stop there.

## Prepare a Mac release

1. Choose a stable `vX.Y.Z` from the request or the scope of the changes. Check local and remote tags and GitHub drafts first. If this version exists, compare its commit and assets and resume only missing steps. Never move a released tag or replace a published archive in place.
2. Update the package version in `Cargo.toml`, regenerate the root entry in `Cargo.lock` with Cargo, update `CFBundleShortVersionString` and increment the integer `CFBundleVersion` in `Info.plist`. Check the diff for dependency churn. Update README archive examples and any affected docs or product claims. Keep historical benchmarks tied to their original versions.
3. Add the versioned entry above. Set `tag` and `version=${tag#v}`. Generate the GitHub body with `python3 scripts/changelog.py notes "$tag" > "target/$tag.md"` after building the site. Review it against the actual signing method. Use a short release title like “Searchlight 0.6.0 · File contents”.
4. On Apple silicon run the following checks. Smoke-test changed interactions with isolated sample data. Only run local history benchmarks when relevant and authorized.

```bash
set -euo pipefail
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
cargo fmt --all -- --check
cargo clippy --release --locked --all-targets -- -D warnings
cargo test --release --locked
DIST_DIR=target/smoke scripts/package.sh
```

5. The package script produces an ad-hoc build for smoke testing. For a public release, use the Developer ID identity in Keychain and the validated Searchlight notary profile, Homebrew openssl@3 and the existing Sparkle key under the bundle ID in Keychain. Never generate a replacement key as part of a routine release. The notarization script signs the stapled ZIP and appcast. Finalize release copy before signing and keep the build number higher than the preceding release. Run the commands below from the repository root. Keep private keys and passwords out of the repository, logs and chat. If credentials or Apple verification fail, stop before publishing. Check the submission ID in the local notary report before retrying an interrupted submission.

```bash
export APPLE_TEAM_ID="$(gh variable get APPLE_TEAM_ID --repo PandelisZ/searchlight)"
scripts/notarize.sh
archive="target/dist/Searchlight-$version-arm64.zip"
scripts/verify-notarized.sh "$archive" "$version"
```

6. After the final archive passes verification, set `"notarized": true` on that release in `site/changelog.json`, rebuild the site and regenerate the notes. Check that the Apple signing statement matches the release. Sign the final ZIP with the maintainer’s configured OpenPGP key from the README. Check for an existing signature before signing. Set `skill_dir` to the directory containing this SKILL.md. Run its helper from the repository root.

```bash
archive="target/dist/Searchlight-$version-arm64.zip"
gpg --batch --armor --detach-sign --local-user "$(git config user.signingkey)" "$archive"
"$skill_dir/scripts/check-package.sh" "$tag" target/dist
python3 -B scripts/appcast.py "$tag" target/dist
```

## Publish and verify

- Confirm the request authorizes publication. Review staged changes and `git diff --cached --check`. Sign the release commit and annotated tag. Ensure main contains the intended release commit and matches the packaged code. Push main and the tag atomically where allowed. Respect branch protections. Check macOS CI for that commit and stop on failures.
- For a fresh release run `gh release create "$tag" --verify-tag --title "$title" --notes-file "target/$tag.md" "$archive" "$archive.asc" "$archive.sha256" target/dist/appcast.xml`. Download the published files into an empty directory with `gh release download "$tag" --dir "$download_dir"`. Run `"$skill_dir/scripts/check-package.sh" "$tag" "$download_dir"` and compare the downloaded ZIP to the local one. Verify both Sparkle signatures with `python3 -B scripts/appcast.py "$tag" "$download_dir"`. Compare the downloaded appcast to the bytes served at `https://github.com/PandelisZ/searchlight/releases/latest/download/appcast.xml`. Check the published archive with `scripts/verify-notarized.sh "$download_dir/Searchlight-$version-arm64.zip" "$version"` and check the Verify Mac distribution workflow. If verification fails, stop before distributing through Homebrew.
- In a clean checkout of `PandelisZ/homebrew-tap`, fast-forward and update only the version and SHA-256 in `Casks/searchlight.rb` using the verified download. Keep `auto_updates true`. Check the cask URL resolves to that archive. Sign the commit and push. Verify the refreshed tap with `brew fetch --cask pandelisz/tap/searchlight` and confirm the version. Avoid changing the user’s installed app or trust settings without authorization.
- Watch the Product page workflow. Releases dispatch a build on main because the Pages environment accepts main only. Check the actual deployment, then verify `https://pandelisz.github.io/searchlight/changelog/#<id>`, `changelog/feed.xml`, and both home page downloads. For version entries the ID includes the v. If the site is stale after deployment, inspect the logs and the latest GitHub release before retrying a main build once with `gh workflow run pages.yml --ref main`.
- After any interrupted mutation, inspect remote state before retrying. Report working links, test and verification results, signing limitations and any outstanding failures.

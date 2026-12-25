# Releasing the desktop app

Paths are relative to `apps/desktop` unless they name a root file.

On `main` with a clean tracked tree, run `bun release patch|minor|major` from the repository root
(`scripts/release.mts`). The script does not check the branch, but the release workflow rejects a
tag whose commit is not on `main`. `bun pm version` is blocked in both packages because it bumps one
`package.json` only. The command bumps the root and desktop packages, Tauri and Cargo, commits as
`chore(release): X.Y.Z`, and creates an annotated `vX.Y.Z` tag. In the same commit it renders the
root `.changes/` files into a new `## X.Y.Z` section of `CHANGELOG.md` and deletes them
(`scripts/changes.mts`, format in `docs/contributing/changelog.md`). Rendering looks every PR and
co-author up through `gh`, so it needs a `gh` login, and it stops before writing anything on a
co-author email that `.changes/co-authors.json` does not classify yet. Its last line says when a
newer Rust is out, and `bun rust-update` moves the pin. Neither ever blocks a release.

`git push --follow-tags` pushes the release commit and annotated tag. The release
workflow waits for CI to pass on that exact commit, builds the signed updater artifacts,
and creates a draft GitHub Release named `vX.Y.Z`. Publishing that draft makes its
`latest.json` available to installed clients and triggers
`.github/workflows/distribute-release.yml`, which waits out the `release` environment's
timer and then rebuilds modrex.net, posts to Discord and submits to WinGet.

Stable and nightly GitHub release bodies use the plain form from `scripts/github-release-body.mts`.
`CHANGELOG.md`, `latest.json` notes and Discord keep linked PRs and contributors, while the site changelog renders the plain release body. The stable `latest.json` is built with empty notes, and `.github/workflows/release-notes.yml` fills them in when the release is published.

`.github/workflows/nightly.yml` publishes the rolling `nightly` pre-release through the same
`desktop-build.yml`. Its stamped version is never committed, and its notes come from
`scripts/nightly-notes.mts`, which reads the `.changes/` files without consuming them. To pause a broken nightly, replace the release's `latest.json` (`gh release upload nightly latest.json --clobber`) with a copy that keeps its `version` and has an empty `platforms` (see the check in `on_open_update.rs`). Keeping the version matters because `scripts/nightly-version.mts` numbers the next dispatch from it.

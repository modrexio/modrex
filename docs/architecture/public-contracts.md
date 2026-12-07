# Public contracts

Six things outside this repository resolve URLs or artifacts that this repository produces. Each
one below has clients that cannot be updated, so the commitment is permanent rather than a
current convention.

## Installed desktop clients

**Bare `vX.Y.Z` tags are desktop releases, and the updater manifest stays reachable at
`https://github.com/modrexio/modrex/releases/latest/download/latest.json`.**

Every copy of Modrex that updates itself polls that URL and verifies what it downloads against a
key compiled into the application. A tag scheme change, a repository move or a release-asset
rename strands every client that cannot reach the new location, because the old one is the only
address they have.

**The tag `nightly` is reserved for one rolling pre-release, and its updater manifest stays
reachable at `https://github.com/modrexio/modrex/releases/download/nightly/latest.json`.**

Installed clients on the Nightly channel read that address. The release must stay a pre-release:
GitHub's `releases/latest` skips pre-releases, and that is all that keeps a nightly away from
stable clients and `install.sh`. The tag never starts with `v`, which belongs to stable releases.

## Desktop versions through 0.12.2

**`modrexio/modrex-index` stays an independent producer of the `latest-index` release, with its
game set and exported schema frozen.**

Those versions fetch
`https://github.com/modrexio/modrex-index/releases/download/latest-index/index.db` and understand
only the schema they shipped with. The current pipeline is separate: it builds in Neon, publishes
per-game SQLite snapshots to R2 at `index.modrex.net`, and the site reads aggregate figures from
`catalog/latest.json`. This repository never publishes a legacy index asset, and the legacy
release never changes shape.

## The Linux install script

**`install.config.json` stays at the repository root**, so
`https://raw.githubusercontent.com/modrexio/modrex/main/install.config.json` keeps resolving.

**`modrexio/mget` stays an independent repository and tag host.** It is a general install engine
used by projects other than Modrex, and `modrex.net/install.sh` is assembled from a pinned `mget`
tag plus that configuration file. Absorbing `mget` here would break the projects that pin it.

## Distribution packages

**Every stable release after 0.17.0 carries `modrex_x86_64.tar.gz` and
`modrex_x86_64.tar.gz.sha256`, and the tarball keeps its `modrex/` tree laid out like `/usr` with
an unmarked binary at `modrex/bin/modrex`.**

AUR, Nix and Flatpak recipes pin a release's tarball by URL and hash and copy its tree into place.
A rename, a new layout or a binary that carries a bundle marker breaks every recipe at once, and a
marked binary also makes Modrex offer updates its package manager should own.
[contributing/linux-packaging.md](../contributing/linux-packaging.md) describes the tarball for
packagers.

## The site's runtime routes

**`modrex.net`, `modrex.net/install.sh` and `modrex.net/api/collect` stay available.**

The first two are how Linux users install and reinstall. The third is the proxy the desktop
application posts opt-in analytics through, and a client that cannot reach it has no fallback
path, so removing the route would fail silently in every installed copy.

These are Cloudflare Pages Functions served from `apps/site/functions/`, which requires the Pages
project root to stay `apps/site`.

## Changing any of this

Adding a new address is free. Moving or removing an existing one is not, because the clients that
depend on it are already installed and will not learn about the change. Treat a change to
anything above as a compatibility break that needs its own plan, not as a refactor.

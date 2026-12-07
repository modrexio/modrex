# Packaging Modrex for a Linux distribution

This page is for anyone writing an AUR package, a Nix derivation, a Flatpak manifest or any
other package that installs Modrex through a package manager. The AppImage, `.deb` and `.rpm`
on the releases page are not affected by anything here. They keep updating themselves.

## Ship the unmarked binary

When Tauri's bundler builds a `.deb`, `.rpm` or AppImage, it writes the package type into the
copy of the binary it packs. Modrex reads that marker at startup. A binary without one is
treated as owned by a package manager, and Modrex then:

- never checks for, downloads or installs updates, and says so under Settings > Updates
- hides the Stable and Nightly channel switch
- does not write its own `nxm://` and `modrex://` handler into `~/.local/share/applications`,
  because your desktop entry already declares both schemes

A package built from the official `.deb` keeps the `.deb` marker, so Modrex would offer updates
it then fails to install. Use one of these instead.

**The release tarball.** Every stable release after 0.17.0 has `modrex_x86_64.tar.gz` and its
`modrex_x86_64.tar.gz.sha256`. The tarball holds a single `modrex/` directory laid out like
`/usr`:

```text
modrex/bin/modrex
modrex/share/applications/modrex.desktop
modrex/share/icons/hicolor/{32x32,64x64,128x128,256x256}/apps/modrex.png
modrex/share/licenses/modrex/LICENSE
modrex/share/licenses/modrex/THIRD_PARTY_LICENSES.md
```

Copying `modrex/` over `/usr` (or your package's prefix) is the whole install. The binary is
built on Ubuntu's CI image and links against the system WebKitGTK, so Nix needs
`autoPatchelfHook` or an equivalent.

**A source build.** From `apps/desktop`, after `bun install --frozen-lockfile`:

```sh
bun run build --no-bundle
```

The binary lands in `apps/desktop/src-tauri/target/release/modrex` without a marker. If your
recipe has to go through a `.deb` (the nixpkgs `cargo-tauri` hook builds one by default), pass
`--no-binary-patching` instead so the bundler leaves the binary alone. Install
`apps/desktop/src-tauri/linux/modrex.desktop` and the PNGs from `apps/desktop/src-tauri/icons/`
yourself. `128x128@2x.png` is the 256x256 icon.

## Runtime dependencies

The official `.deb` declares `libwebkit2gtk-4.1-0` and `libgtk-3-0`. Modrex also runs two
programs by name: `xdg-open` for links and folders, and `curl` for the News tab, because
curl is the one client paydaythegame.com's bot check lets through.

## Check the result

Check the binary your package actually installs, not the one you built. It must still contain
the bundler's placeholder:

```sh
grep -a -o __TAURI_BUNDLE_TYPE_VAR_UNK /usr/bin/modrex | wc -l   # prints 1
```

Then start Modrex and open Settings > Updates. It should say that updates come from your package
manager, with no check button and no channel switch. Open an `nxm://` link from a browser with
Modrex closed, and again with it running. Both should reach the same window.

The desktop entry uses `Exec=modrex %u`, so `modrex` has to be on `PATH`. On Nix that is what
keeps link launches going through the wrapper rather than the store path behind it.

A user who ran the AppImage or the `.deb` before may still have the handler those builds wrote,
`~/.local/share/applications/modrex-handler.desktop`, set as the default for both schemes. Links
then open the old copy. Check and switch it like this, using your package's desktop file name:

```sh
xdg-mime query default x-scheme-handler/nxm
xdg-mime default modrex.desktop x-scheme-handler/nxm x-scheme-handler/modrex
```

## Nightly builds

Modrex's nightly channel exists only for the builds that update themselves. A `-git` package
built from `main` reports the version committed on `main`, which is the last stable version,
not a nightly number. Say so in the package description so bug reports can be told apart.

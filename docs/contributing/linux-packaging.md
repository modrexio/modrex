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
modrex/share/icons/hicolor/*/apps/modrex.png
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
`apps/desktop/src-tauri/linux/modrex.desktop` and the icons from
`apps/desktop/src-tauri/icons/linux/` yourself. Copy `hicolor/` into `share/icons/`, then install
`256x256.png` and `512x512.png` as `apps/modrex.png` in the hicolor folders of the same names. Keep
the `@2` folders, because some desktops draw a blurry icon on HiDPI screens without them.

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

## Flatpak

Modrex detects its sandbox by `/.flatpak-info` and then does the following on the host, since a
mod manager that only sees its own sandbox would launch games inside it and never see them run:

- starts games picked by folder through Flatpak's `HostCommand`, and Steam the same way when
  the game has launch options. A Steam root under `~/.var/app/com.valvesoftware.Steam/` is
  started as `flatpak run com.valvesoftware.Steam`. Without launch options, a Steam game opens
  through its `steam://` link like any other.
- checks whether a game is running, and stops it, with `ps` and `kill` through
  `flatpak-spawn --host`. If that fails, Modrex reports an error rather than assuming the game is
  closed, because it refuses to change some game files while the game runs.

So the manifest needs these permissions besides the usual display, network and IPC ones:

```text
--talk-name=org.freedesktop.Flatpak
--own-name=modrex.SingleInstance
```

The first one is a deliberate hole in the sandbox, so this manifest belongs in your own Flatpak
repository and would not pass Flathub review as it is.

The second keeps a Flatpak Modrex and a native one from running at the same time and writing to
the same game folder. Both claim the same D-Bus name, and whichever starts second hands its
arguments to the first and exits. At startup the Flatpak build confirms it really holds the name,
and if it cannot, it shows an error and quits before touching any game files.

Modrex also needs read and write access to the folders the games live in, which for Steam means
every library listed in `libraryfolders.vdf`, plus the Discord socket if Rich Presence should
work. It finds those libraries through the Steam folder itself, so grant that too. A Steam
installed as a Flatpak keeps it in `~/.var/app/com.valvesoftware.Steam/`, which `--filesystem=home`
does not cover and needs its own grant. Without the Steam folder, Modrex refuses to launch a game
that has launch options instead of starting it without them.

Keep Tauri's identifier as it is, since the single instance name above comes from it. The
Flatpak app ID (for example `net.modrex.Modrex`) decides where data lives,
`~/.var/app/<app id>/`, so a Flatpak starts with fresh settings even when a native copy is
installed. It also names the exported desktop file and icon, which `flatpak-builder` renames
with `rename-desktop-file` and `rename-icon`.

## Nightly builds

Modrex's nightly channel exists only for the builds that update themselves. A `-git` package
built from `main` reports the version committed on `main`, which is the last stable version,
not a nightly number. Say so in the package description so bug reports can be told apart.

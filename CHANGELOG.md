# Changelog

All notable changes to Modrex are documented in this file. Each version's section becomes the GitHub release body and the in-app update notes. Unreleased changes live as files in [.changes/](.changes/), which `bun release` collects into the next version's section, see [docs/contributing/changelog.md](docs/contributing/changelog.md).

Upcoming changes: see the [nightly release notes](https://github.com/modrexio/modrex/releases/tag/nightly).

## 0.18.0

### Added

- Added your Nexus Mods avatar and name to Settings. ([#259](https://github.com/modrexio/modrex/pull/259))
- Added changelogs, tags, author avatars and requirements to Nexus mod pages. ([#259](https://github.com/modrexio/modrex/pull/259))
- Nexus Premium downloads now start inside Modrex. ([#259](https://github.com/modrexio/modrex/pull/259))
- Added a tag filter to Nexus Mods Browse. ([#259](https://github.com/modrexio/modrex/pull/259))
- Added "Open in Modrex" badge links for mod authors. ([#266](https://github.com/modrexio/modrex/pull/266))

### Changed

- Renamed Simplified Chinese to 简体中文 in the language picker. ([#236](https://github.com/modrexio/modrex/pull/236), [#259](https://github.com/modrexio/modrex/pull/259))
- Refreshes and multi-file installs are faster. ([#246](https://github.com/modrexio/modrex/pull/246), [#259](https://github.com/modrexio/modrex/pull/259))
- Adult Nexus mods are hidden and blurred by default. ([#259](https://github.com/modrexio/modrex/pull/259))
- Nexus Mods failures now show a clear message. ([#259](https://github.com/modrexio/modrex/pull/259))
- Nexus Mods support is no longer marked as beta. ([#259](https://github.com/modrexio/modrex/pull/259))
- Nexus Mods requests now retry during brief outages. ([#259](https://github.com/modrexio/modrex/pull/259))
- Signing out of Nexus Mods now also revokes Modrex's access. ([#259](https://github.com/modrexio/modrex/pull/259))
- Nexus Mods update checks are faster and catch replaced files. ([#259](https://github.com/modrexio/modrex/pull/259))
- Modrex recognizes more installed Nexus mods and their exact versions. ([#260](https://github.com/modrexio/modrex/pull/260))
- Linux windows now have rounded corners, shadows and borders. ([#262](https://github.com/modrexio/modrex/pull/262))

### Fixed

- Fixed the PAYDAY 3 mod loader's controls. ([#234](https://github.com/modrexio/modrex/pull/234))
- Fixed removing and reinstalling UE4SS. ([#234](https://github.com/modrexio/modrex/pull/234), [#259](https://github.com/modrexio/modrex/pull/259))
- Fixed stutter while gallery images load. ([#246](https://github.com/modrexio/modrex/pull/246))
- Fixed mods swapping places in the Installed list. ([#246](https://github.com/modrexio/modrex/pull/246))
- Fixed Nexus identification stopping after one mod and holding up installs. ([#259](https://github.com/modrexio/modrex/pull/259))
- Fixed Nexus downloads losing their review when they launched Modrex. ([#259](https://github.com/modrexio/modrex/pull/259))
- Fixed Nexus updates leaving the old file installed. ([#259](https://github.com/modrexio/modrex/pull/259))
- Fixed profile imports getting stuck on missing or timed-out Nexus files. ([#259](https://github.com/modrexio/modrex/pull/259))
- Stalled downloads now fail instead of hanging forever. ([#259](https://github.com/modrexio/modrex/pull/259))
- Fixed choppy scrolling in large windows on Linux. ([#261](https://github.com/modrexio/modrex/pull/261))
- Fixed blurry Linux launcher icons (AppImage users: rerun the installer). ([#264](https://github.com/modrexio/modrex/pull/264))
- Fixed Settings shifting after startup. ([#265](https://github.com/modrexio/modrex/pull/265))
- Fixed folder rename and create failures passing silently. ([#268](https://github.com/modrexio/modrex/pull/268))
- Fixed identifying mods whose archives use backslash paths. ([#271](https://github.com/modrexio/modrex/pull/271))
- Fixed identifying some PAYDAY: The Heist .pdmod mods. ([#272](https://github.com/modrexio/modrex/pull/272))
- Stopped installing macOS __MACOSX folders as mods. ([#273](https://github.com/modrexio/modrex/pull/273))

### Contributors

Thank you to everyone who contributed to this release: [@illianezheviasov](https://github.com/illianezheviasov), [@ShulhaOleh](https://github.com/ShulhaOleh), [@TarekLP](https://github.com/TarekLP)

## 0.17.0

### Added

- Added Cyberpunk 2077 support for Steam and the Epic Games Store. ([#199](https://github.com/modrexio/modrex/pull/199) by [@TarekLP](https://github.com/TarekLP))
- Added a setting to make the interface's corners sharper or rounder. ([#199](https://github.com/modrexio/modrex/pull/199) by [@TarekLP](https://github.com/TarekLP))
- Added pink as an accent color. ([#199](https://github.com/modrexio/modrex/pull/199) by [@TarekLP](https://github.com/TarekLP))
- Added a Nightly update channel for testing new features early. ([#214](https://github.com/modrexio/modrex/pull/214))
- Added short animations to dialogs, menus, tooltips and buttons. ([#224](https://github.com/modrexio/modrex/pull/224))
- Added mod profiles for each game. ([#226](https://github.com/modrexio/modrex/pull/226))
- Added sharing and importing profiles. ([#226](https://github.com/modrexio/modrex/pull/226))

### Changed

- The purple accent color is now deeper. ([#199](https://github.com/modrexio/modrex/pull/199) by [@TarekLP](https://github.com/TarekLP))
- Usage analytics now include your language. ([#212](https://github.com/modrexio/modrex/pull/212))
- Folder names being edited no longer show a focus outline. ([#226](https://github.com/modrexio/modrex/pull/226))
- Launching without mods now uses the game's .modrex folder. ([#226](https://github.com/modrexio/modrex/pull/226))

### Fixed

- Fixed PAYDAY 3 and Crime Boss mods set aside for a launch without mods being deleted when their folder was recreated while the game ran. ([#199](https://github.com/modrexio/modrex/pull/199) by [@TarekLP](https://github.com/TarekLP))
- Fixed a failed update install leaving Modrex with no window. ([#214](https://github.com/modrexio/modrex/pull/214))
- Fixed interface errors missing from the log. ([#214](https://github.com/modrexio/modrex/pull/214))
- Fixed the mods folder being recreated during a launch without mods. ([#214](https://github.com/modrexio/modrex/pull/214))
- Fixed update checks and downloads hanging on a stalled connection. ([#214](https://github.com/modrexio/modrex/pull/214))
- Fixed update checks wrongly saying you're up to date. ([#214](https://github.com/modrexio/modrex/pull/214))
- Fixed the page selector flickering on Nexus Mods. ([#222](https://github.com/modrexio/modrex/pull/222))
- Fixed disabled hand-installed Diesel mods reappearing as new mods. ([#226](https://github.com/modrexio/modrex/pull/226))
- Fixed ModWorkshop installs removing Nexus mods with the same id. ([#226](https://github.com/modrexio/modrex/pull/226))
- Fixed bursts of requests running into ModWorkshop's rate limit. ([#226](https://github.com/modrexio/modrex/pull/226))
- Fixed reinstalls moving a mod's files into one folder. ([#226](https://github.com/modrexio/modrex/pull/226))

### Contributors

Thank you to everyone who contributed to this release: [@illianezheviasov](https://github.com/illianezheviasov), [@ShulhaOleh](https://github.com/ShulhaOleh), [@TarekLP](https://github.com/TarekLP)

## 0.16.1

### Added

- Added graphics config shortcuts for PAYDAY 3 and Crime Boss: Rockay City.
- Added movie replacements for PAYDAY 3 on the Microsoft Store.
- Added PAYDAY 3 heist, story and tutorial movies to movie replacements.
- Added Ready or Not support for the Epic Games Store and Microsoft Store.

### Changed

- Movie replacements offer only movies found in the game folder.
- Movie replacements preselect files with a clear destination.
- Movie replacements describe each game movie and show the mod author's instructions.

### Fixed

- Fixed Engine.ini presets for PAYDAY 3 on Steam not applying in game.
- Fixed newer .bk2 movie mods being rejected.
- Fixed unused movie and INI backups piling up on disk.
- Fixed dropped movie and INI files getting stuck on Installing.
- Fixed MP4 movie mods made with ffmpeg being rejected.
- Fixed some windows still showing the old scrollbar.
- Fixed Nexus mods installed by drag and drop not being recognized.
- Fixed endless loading cards for mods installed from a dropped archive.
- Fixed Epic copies not being found when Epic kept an old install record.

## 0.16.0

### Added

- Added Ready or Not support.
- Added reversible .bk2 movie replacements and Engine.ini presets for supported games.
- Added shortcuts to open game configuration files.
- Added a Health Check scan for known movie mods.
- Added Polish as a language option for the app's interface.
- Added a Health Check warning for mods missing their .ucas and .utoc files.
- Added a Leftover files tab to Health Check for removing unused .ucas and .utoc files.
- Added translation coverage and contributor credits in language settings.
- Added tabs to Installed Mods for games that keep mods in more than one folder.
- Added Instagram to Settings > About.
- Added PAYDAY 3 Mod Loader (PDML) support, including a repair for PDML mods installed as loose paks.

### Changed

- Mod descriptions now look the way they do on ModWorkshop and Nexus.
- Scrollbars now float over the content, so pages no longer shift when one appears.
- Health Check stays open while it reinstalls mods or installs dependencies, reinstalls mods one at a time, and shows which ones failed.
- Installed mods show their source under the card instead of over the picture.
- Browse Mods names the mod source in every game.
- PAYDAY: The Heist no longer asks for PDTHModOverrides, which the game now includes.
- Empty pages now have icons.
- Sign in to Nexus Mods right from Browse Mods.
- Installed Mods loads more smoothly.

### Fixed

- Fixed the delay when opening a game and the loading flashes when returning to Installed or Browse.
- Fixed list view drag and drop and mod menu.
- Fixed slowdowns when downloading large mods.
- Fixed interacting with popups accidentally dragging mods behind them.
- Fixed game error banners remaining visible after a successful refresh.
- Fixed missing installation progress on mod pages.
- Fixed PAYDAY 3 Xbox builds not being detected as running.
- Fixed Linux builds disabling graphics acceleration.
- Fixed Restart & Install not restarting Modrex on Linux after installing an update.
- Fixed updates offering older versions.
- Fixed UE4SS mods installing to a folder PAYDAY 3's UE4SS does not read.
- Fixed reordering or moving PAYDAY 3 and Crime Boss mods leaving their .ucas and .utoc files behind.
- Fixed deleting a folder also deleting its mods' .ucas and .utoc files.
- Fixed broken formatting, images and videos in mod descriptions.
- Fixed popups closing when resizing the window.
- Fixed updates of multi-file mods skipping renamed files.
- Fixed installing a mod during a launch without mods keeping your other mods from being restored.
- Fixed older UE4SS releases installing as Lua mods.
- Fixed PAYDAY: The Heist showing the wrong DAHM install status.
- Fixed News showing an empty feed instead of an error.
- Fixed Nexus Mods sign-in giving no feedback.
- Fixed mod pages showing the wrong version.
- Fixed wrong update notices for Nexus mods.

### Security

- Mod descriptions can no longer use inline styles to draw over the rest of Modrex.

## 0.15.2

### Changed

- Mods that download from outside ModWorkshop no longer appear in the updates list.

### Fixed

- Fixed Update in the updates list opening the mod's page instead of installing the update.
- Fixed Reinstall swapping a mod's chosen file for a different one.
- Fixed updating a mod with several paks leaving the old paks behind or asking which paks to install again.
- Fixed updating a PAYDAY 2 or RAID mod leaving files from its old version behind.
- Fixed an already updated mod staying in the updates list.
- Fixed a mod's Downloads tab showing only its first 20 files.

## 0.15.1

### Added

- ModWorkshop mod links inside a mod's description, changelog, file notes and instructions now open that mod's page in Modrex instead of the browser.
- The back mouse button, Alt+Left and the keyboard Back key now leave a mod's page.

### Fixed

- Fixed update progress and restart controls disappearing from the update popup.
- Fixed window resizing dismissing the update popup.
- Fixed global settings reopening the last game's settings.
- Fixed ModWorkshop update detection and restored identification index refreshes after an upstream API change.
- Fixed Browse hiding category and tag filter loading failures when a request fails.

## 0.15.0

### Added

- Added Italian as a language option for the app's interface.
- Added Simplified Chinese as a language option for the app's interface.
- Added a viewer for browsing the contents of installed Unreal Engine pak mods.
- Added an optional Windows setting to start SISR before games launched from Modrex, with setup and launch-failure warnings.
- Added a setting to choose the app's accent color.
- Modrex now names which UE4SS release is installed, and can replace it with another or remove it. Both say what they change and what they keep first.

### Changed

- Startup no longer runs the Microsoft Store lookup for a game more than once at a time.
- The game picker no longer changes which copy of a game is selected while working out which games are installed.
- PAYDAY 3 no longer asks for the -fileopenlog launch option, which the game stopped reading in Update 3.8.

### Fixed

- Fixed installing a file from the Manage Files list picking the wrong one when a mod's archive holds two files with the same name in different folders.
- Fixed installing the wrong file from an archive that contains two entries whose names look the same, such as a mod packaged with both forward and back slashes in its paths. Each entry you pick now installs its own contents.
- Fixed Nexus Mods sign-in and website mod downloads not reaching Modrex on Linux.
- Fixed enabling or disabling a mod being reported as done when its files could not be moved, such as while the game is running.
- Fixed a mod being left split between folders when its .ucas or .utoc file could not be moved with its pak.
- Fixed mod folders and load order being lost when Modrex could not read its saved mod list.
- Fixed dragging a mod's archive onto Modrex moving that mod out of the folder it was filed in, unlike installing it from its page.
- Fixed uninstalling a PAYDAY 3 mod deleting another mod's files.
- Fixed one UE4SS release reading as installed on another release's page, leaving no way to switch between them.
- Fixed installing UE4SS leaving an older one hooked into the game beside it.
- Fixed your own Lua mods being left in the old folder when a UE4SS update moves where the loader reads them.

### Security

- Opening the log from Settings now opens the log file itself instead of writing a copy to a predictable name in the system temporary folder, which another program could have redirected at one of your own files.
- Cleanup after installing a .pdmod file or a loose non-archive file can no longer reach outside the files Modrex staged, and refuses a link rather than following it out of the temporary folder.
- Archives waiting on a choice, such as picking which files to install, are now tracked by Modrex itself rather than by a file path passed back from the interface, so only the archive Modrex staged can be opened or removed.

## 0.14.0

### Added

- Added German as a language option for the app's interface.
- Added Ukrainian as a language option for the app's interface.
- Added X and Bluesky links to the website and to app's Settings > About.

### Changed

- Modrex now recognizes a mod from what its own files say, not only from whether ModWorkshop lists it. Mods published on an author's own site, a GitHub repository, or a service that has since shut down are recognized, listed under the name and version they declare rather than their folder name, and no longer appear under Health Check's "Unidentified".
- Mods and news articles without a picture now show a placeholder icon instead of the words "No image".
- Mod pages now keep the banner area for mods that have no image, instead of collapsing it.

### Fixed

- Fixed PAYDAY 2, PAYDAY: The Heist and RAID mods whose ModWorkshop download is hosted elsewhere, such as GitHub or an author's own site, never being recognized.
- Fixed some asset-replacement mods, the ones installed into `assets/mod_overrides`, never being recognized.
- Fixed some PAYDAY 2 mods hosted as RAR archives on ModWorkshop failing to be recognized.
- Fixed a mod being matched to an unrelated ModWorkshop page whose title merely ended with the mod's folder name, such as "Bag Contour" matching "Blue Bodybag Contour".
- Fixed a mod that was recognized only after a later index update never being offered updates again.
- Fixed Settings opened from the game picker still showing the "Restore mods" notice and installing dragged-in mod files into the last opened game.
- Fixed Modrex using the wrong copy of a game installed on more than one store, which made installed mods look like they had vanished.
- Fixed an expired Nexus Mods sign-in failing silently.
- Fixed installed Nexus mods not recovering their details and update checks after signing in again, until the app was restarted.
- Fixed Nexus Mods requests failing until the app was restarted when Nexus rejected a sign-in before it was due to expire.
- Fixed oversized mod thumbnails in the Installed list view.
- Fixed the Linux AppImage showing a black window instead of the app on systems with newer graphics drivers.
- Fixed Modrex not starting on Linux systems that do not have xdg-utils or desktop-file-utils installed.
- Fixed the browser, Steam and other programs opened from Modrex's Linux AppImage failing to start.

## 0.13.0

### Added

- Added Nexus Mods as a second mod source for PAYDAY 3, PAYDAY 2, PAYDAY: The Heist, and Crime Boss: Rockay City. Browse and install through OAuth sign-in and website mod-manager downloads, choosing between ModWorkshop and Nexus Mods from the top of the Browse page.
- Unrecognized Nexus mods can now be identified by matching them against Nexus's own listings: dragged-in archives at drop time, and already-installed mods automatically or on demand from a mod's options menu.
- New About tab in Settings with project info and quick links to the GitHub repository, GitHub Sponsors, Discord, and modrex.net.
- A one-time banner asking for a GitHub star, shown once ever after the 10th successful mod install (and at least a week of use). Dismissing it is permanent.
- Added support for RAID: World War II: browse, install, and manage its mods (SuperBLT and legacy RaidBLT script mods plus asset override packs, all installed into the game's `mods` folder as the current loader expects), with one-click install and dependency detection for the RAID-SuperBLT mod loader.
- Browse now lets you filter mods by tag, choosing tags to include or exclude.
- New Storage section in Settings to clear cached data and reset app settings to defaults.
- New buttons in Settings to open the game folder, each of its mod folders, and Modrex's data and install folders.
- Mods can now be installed by dragging files from the file explorer into the window.
- Added a Language setting for the app's interface: English and Russian.

### Changed

- Loading placeholders now use one consistent design across mod cards, mod details, galleries, downloads, formatted text, and the Settings page.
- Replaced the native title bar with a custom one, unified across all platforms.
- Improved app startup time.
- Redesigned the startup screen as a compact window with loading progress.
- Mod licenses now show as their own tab on the mod page with full formatting.
- Redesigned the mod page:
  - Mod details (downloads, likes, views, version, dates, and links) moved into an info panel that stays visible while you scroll.
  - The panel now credits everyone who worked on the mod, with avatars and roles, not just the author. Clicking a person opens their ModWorkshop profile.
  - Each contributor with a donation link gets their own donation button, labeled with where it leads (PayPal, Ko-fi, GitHub Sponsors, and more).
  - Mods with a public repository get a Repository row showing where the code is hosted (GitHub, GitLab, or Bitbucket), replacing the plain "Source" link.
  - Banners keep the same proportions as on ModWorkshop instead of being cropped to a fixed height.
  - Descriptions and dependency lists use the full page width.
- The Dependencies & Instructions tab now lists dependencies in the author's intended install order, numbered, with instructions below.
- The PAYDAY 2 Diesel 3.0 notice no longer appears at startup.

### Fixed

- Fixed automatic updates for Linux DEB and RPM installations.
- Fixed popup windows resizing and shifting position as their contents changed, most noticeably when switching tabs in the mod health check.
- Fixed the download progress bar sometimes remaining visible after a mod finished installing.
- Fixed the game picker's "Installed only" filter sometimes hiding installed games.
- Fixed installed mods not being recognized on slower internet connections, where the mod identification data could time out before it finished downloading.
- Fixed a rare case where an interrupted background update left the mod identification data unreadable, keeping installed mods unrecognized until the next refresh.
- Fixed the Settings > Game tab's launcher selector staying disabled with no explanation while launcher detection was still running in the background; it now shows a detecting indicator instead.
- Fixed mods whose names contain characters such as `%` or `_` not being recognized by name.
- Fixed the app not remembering which tab you were on after switching games.
- Fixed the analytics consent prompt not appearing on first launch until a game was selected.
- Fixed the game picker still acting on the previously selected game, which could show a game-specific notice or the wrong Discord status while no game was chosen.
- Fixed mod cards varying in height depending on their title and description length, which made grid rows uneven across Browse and Installed.
- Fixed installing multiple files from one archive keeping only the last selected file, as each file's install removed the previously installed one.
- Fixed an empty duplicate folder appearing next to a mod's card when the mod's files span that folder and the top level.
- Fixed PAYDAY: The Heist reporting every mod loader dependency as missing in the health check, which checked for PAYDAY 2's SuperBLT instead of PDTH's own loaders.
- Fixed a mod loader showing as installed immediately after installing it while installing the mod still reported it missing. Loader status is now re-checked against the game folder instead of assumed, which also corrects PAYDAY 2's Diesel 3.0 branch, where SuperBLT cannot work even when its file is present.
- Fixed dependencies that need a manual choice, such as picking from a multi-file archive, doing nothing when installed from a mod's Dependencies tab. They now explain that the dependency has to be installed from its own mod page.
- Fixed overlapping operations on the same game, such as a download finishing while the mod list refreshed, being able to discard each other's changes to the installed mod list.
- Fixed the "mods are hidden" warning sometimes never clearing after launching PAYDAY 2 or PAYDAY: The Heist without mods.
- Fixed the Launch and Launch Modded buttons showing in Settings when it was opened without a game selected.
- Fixed several dialogs missing a close button in the top corner, so every dialog can now be closed with an X.
- Fixed the Linux app not having a proper icon in the taskbar, application menu, and window switcher.
- Fixed dragged-in downloaded archives being named after the download's filename instead of the mod's real name.
- Fixed selecting a folder that is not a valid game installation being accepted without warning and then silently cleared on the next refresh; the folder is now rejected with an explanation.
- Fixed the game folder picker always naming PAYDAY 3 in its title regardless of which game was being configured.

### Security

- Prevented external URL query parameters from being reinterpreted as Windows shell commands.
- Hardened thumbnail caching to reject unsafe image filenames.
- Mod descriptions are now sanitized before rendering: scripts, event handlers, and unsafe HTML from mod pages are stripped, while formatting, images, colored text, and video embeds keep working.
- Prevented maliciously crafted color tags in mod descriptions from stalling the app.
- Archive extraction now stops once an archive expands far past its own size, so a malformed or malicious mod archive cannot fill the drive.

## 0.12.2

### Changed

- Game detection now skips store launchers that aren't installed and logs each probe, making startup hangs diagnosable from the log.

### Fixed

- Fixed the app freezing at startup ("Modrex is not responding") when game detection hit a disconnected network drive, card reader, or stuck Windows service.
- Fixed Xbox game detection not finding games installed on drive letters beyond G:.

## 0.12.1

### Added

- Added a notice when PAYDAY 2's Diesel 3.0 beta is detected, pointing to the community SuperBLT port.

### Fixed

- Fixed PAYDAY 2 not being detected after the Diesel 3.0 beta update, which renamed the game executable.
- Fixed the app not restoring to the game picker on relaunch when it was the last active view before closing.

## 0.12.0

### Added

- Added support for `.pdmod`.
- Added Discord Rich Presence showing the active game on profile.
- Added a Health Check on the Installed page, scans all mods and groups issues by category, with bulk actions to fix them:
  - Missing files
  - Broken archives
  - Outdated installs
  - Unrecognized mods
  - Missing dependencies
  - Available updates
- Added Settings access from the Game Picker Window.
- Added an "Outdated" badge in Manage Files for leftover duplicate files left behind when a mod's download switched between a plain file and an archive.
- Install button on Browse Mods now shows download percentage and a progress bar while a mod is downloading.
- Loading screen now shows how many mods have been scanned during the identification phase.
- "Update All" button now shows progress counter during a batch update.
- Added a per-mod options menu on installed mod cards.
- Added a clear button to the game picker search field.
- Missing-dependencies dialog now shows download progress on install buttons, lets you open a dependency's detail page by clicking its row, and adds an "Install all" button when multiple dependencies can be auto-installed.

### Changed

- Settings is now organized into three tabs.
- Release artifact filenames now include an architecture suffix (`modrex_x86_64.exe`, `modrex_x86_64.deb`, `modrex_x86_64.rpm`, `modrex_x86_64.AppImage`).

### Fixed

- Fixed the missing-dependency warning not appearing when installing a mod that has multiple downloadable files.
- Fixed updates not being detected for mods whose download switched between a plain file and an archive, which could leave an old copy installed alongside the new one.
- Fixed Settings remembering the wrong tab when switching between the game picker's global settings and per-game settings.
- Fixed ghost buttons and navigation tabs showing no hover feedback, making their click targets unclear.
- Fixed Browse Mods page numbers disappearing briefly when changing the search, sort, or category filter.
- Fixed old Browse Mods results briefly flashing when changing filters before the new page loaded.
- Fixed download progress stopping to update when switching away from the mod detail page and back during a download.
- Fixed updating a mod resetting it to enabled even if it was disabled before the update.
- Fixed a mod card on Browse Mods becoming permanently frozen in a loading state after updating it from the Installed page.
- Fixed Crime Boss mods that default to disabled in-game being impossible to enable from Modrex after the game created their settings file on first launch.
- Fixed the Update window still prompting to pick files for multi-pak mods when the mod author renamed the archive entries between versions.

## 0.11.1

### Added

- Added an Xbox PAYDAY 3 setting to remove BugSplat crash reporter files before launch.

### Fixed

- Fixed updating multi-pak mods unnecessarily re-prompting to pick files instead of reinstalling the previously selected ones, and fixed "Update All" stalling until manually resumed whenever that prompt did appear.

## 0.11.0

### Added

- Added an in-app News tab per game.
- Added Crime Boss: Rockay City support.
- Added search and an installed-only filter to the game picker.
- Added UE4SS support.

### Changed

- Improved modworkshop API request performance and pacing.

### Fixed

- Fixed empty Installed folders disappearing after their last mod was uninstalled.
- Fixed mods that ship separate .ucas/.utoc data files alongside their .pak.
- Fixed mods staying permanently unrecognized after a missed identification.
- Fixed a redundant leading "v" before mod versions in dependency and update lists.

## 0.10.0

### Added

- Added PAYDAY 2 support, including browsing, installing, enabling/disabling, and launching mods.
- Added PAYDAY: The Heist support, including DAHM and mod_overrides handling.
- Added a first-launch welcome screen for game selection.
- Added per-game settings, with migration from the previous single-game configuration.
- Added Discord and Documentation links in the UI.
- Added opt-in usage analytics with a first-run consent dialog and Settings toggle.
- Added one-click SuperBLT installation from dependency warnings.
- Added RAR archive support for mod installation.
- Added support for host-mod content packs.
- Added reinstall support for installed mods whose files are missing.
- Added Manage Files improvements, including search, batch enable/disable, cleaner filenames, and missing-file rows.

### Changed

- Renamed the app data identifier to `modrex` with migration support for existing installs.
- Replaced browser title hints with app tooltips throughout the UI.
- Improved dependency warnings for manual/offsite dependencies and SuperBLT.

### Fixed

- Fixed link-only mod dependencies opening as install errors instead of browser links.
- Fixed update badges appearing when an installed version could not be determined.
- Fixed modworkshop rate-limit issues during rapid browsing and refreshes.
- Fixed browse-page scroll reset behavior after filters, sorting, search, category, or page changes.
- Fixed swallowed install errors on the mod detail page.
- Fixed incorrect version formatting on the mod detail page.
- Fixed stale game state flashing during game switches.
- Fixed invalid game paths remaining after the game executable is removed.
- Fixed launcher selection being reset after game path validation.
- Fixed launch-without-mods behavior for BLT-based games.
- Fixed Manage Files filename display and toggle behavior.
- Fixed Settings dropdown scrolling.
- Fixed upgrade migration from the old `pd3-mod-manager` app identifier.

### Security

- Added a Content Security Policy for the app window.
- Added external URL scheme allowlisting before opening links.
- Hardened archive extraction against path traversal entries.

## 0.9.1

- Added a manual refresh button to the installed mods header
- Mod images are now cached on disk
- Added support for installing .7z and .tar.gz / .tar.xz archives
- Fixed the installed mods count showing the number of files instead of unique mods
- Performance improvements to the installed page and update detection

## 0.9.0

- **.zip mods now install directly**
- Mods with files spread across folders now appear as a single card
- Browse page is now instant when switching tabs — results are cached
- Installed page loads instantly on restart
- Sort order and sidebar state are remembered between sessions
- Launcher icons now shown in Settings
- Mods marked by their author as incompatible with mod managers can no longer be installed

## 0.8.0

- **The app has been renamed from PD3 Mod Manager to Modrex**
- Migrated from Electron to Tauri v2
- Fixed mod cards showing as permanent loading skeletons for manually placed or unrecognized pak files
- Fixed mods with multiple .pak files not accumulating correctly on install - each file now tracks independently
- Fixed installed pak files getting removed when updating a multi-file mod
- Fixed update detection incorrectly flagging mods with multiple installed versions
- Fixed folder assignment being lost when updating a mod
- Fixed missing mods appearing in the available updates list
- Fixed game path detection not accepting paths identified by launcher marker files
- Fixed launch options not showing for Steam and Epic launchers
- Added "N files" badge on Browse page mod cards when the mod is already installed with multiple files
- Added error state on mod cards when an update fails
- Removed the Reset button from the game path settings section

## 0.7.2

- Fixed Xbox Game Pass: game now launches correctly instead of opening the Xbox app
- Fixed Xbox Game Pass: game is now detected in non-default install locations
- Fixed modworkshop API errors (429) when browsing mods or opening the app with many mods installed
- Xbox: launch options field is now disabled with a note explaining how to set `-fileopenlog` in the Xbox app instead

## 0.7.1

- Fixed Xbox / Game Pass support (game now launches correctly, custom install locations are detected)
- Fixed update banner reappearing after updating mods
- Fixed Browse Mods failing to load when many mods are installed

## 0.7.0

- **Added support for Epic Games Store and Xbox Game Pass versions of PAYDAY 3**
    - The Settings page now shows a launcher selector when PAYDAY 3 is detected on multiple platforms
    - Fixed a bug where updating a mod that received a new file ID would leave the old .pak on disk and reset the mod's load order position
    - Fixed the app making failed API requests for unrecognized mods, which could cause slowdowns on the Installed tab
    - Fixed rate limiting errors when loading metadata for large mod libraries
    - Lightened the app background color

## 0.6.0

- Mod description, changelog, and downloads pages now support YouTube and Streamable video embeds — click the thumbnail to play inline
- Collapsible sections in mod descriptions now render correctly and can be expanded
- Tables and other rich formatting in mod descriptions now display properly
- Changelog is now a separate tab; Dependencies & Instructions tab is hidden when there is nothing to show
- Code blocks in mod descriptions now have syntax highlighting matching modworkshop's style
- Colored text in mod descriptions (modworkshop color tags) now renders correctly
- Downloads tab redesigned to match modworkshop's layout with per-file thumbnails
- File format and size are now shown in the install button; the file label badge moved to the file name area
- Install Files dialog redesigned to match the downloads tab style

## 0.5.1

- Added skeleton loading screens on Browse and Installed pages
- Added enable/disable toggle directly on folder headers to bulk-toggle all mods inside a folder
- Replaced the browser's default delete confirmation popup with a proper in-app dialog
- Fixed mod reorder drag-and-drop not registering on the first hover in list mode
- Fixed inconsistent gaps between mod cards and folders in grid view
- Fixed folder header buttons and toggles being misaligned
- Fixed the game running indicator getting stuck when the game exits before the first poll
- Softened the file open log warning — it's a recommendation, not a requirement

## 0.5.0

- Added subfolder support — folders can now contain other folders at any depth
- Mods with multiple installed files are now grouped as a single card with a file count badge in list view
- File labels (Main, Optional) now appear as colored badges in the install dialog
- Fixed renaming a folder in the app not renaming the actual directory on disk
- Folder names now preserve spaces and uppercase letters on disk
- Fixed mod drag indicator not appearing over button areas in list view
- Fixed folders appearing interleaved with mods after drag-and-drop reordering
- Fixed new mod installs sometimes getting a priority that conflicts with a sibling folder

## 0.4.0

- The app now shows a loading screen on startup instead of a white flash while the window initialises.
- When auto-detection can't find your PAYDAY 3 installation, the Browse page now shows a Configure in Settings link so you can set the path in one click.
- Manually selecting a game folder now validates that it is a real PAYDAY 3 installation and shows an inline error if it isn't.
- Mod identification is more reliable: the app falls back to a name-based lookup when a .pak file's SHA256 hash isn't in the index, and correctly uses the mod's version when the index entry has an empty version field.
- Fixed an edge case where manually-placed mods could be assigned no version instead of the correct one from modworkshop.
- Added an Open log file button in Settings to make it easier to attach logs to bug reports.

## 0.3.0

- Untracked .pak files dropped manually into the mods folder are now matched against a remote SHA256 index of all modworkshop PD3 mods — matched mods
  appear with their real name, cover image, and version
    - SHA256 is stored on install so mods renamed or moved on disk are re-identified automatically
    - Clicking a launch button now immediately shows a spinner and disables both buttons until the game process is detected
    - Fixed .pak files in the disabled folder not being ignored by the game — they are now renamed to .pak.disabled so UE5 skips them correctly
    - Fixed mod state being read from the wrong location during a vanilla (no-mods) session
    - Fixed game path not refreshing when the app window regains focus
    - Fixed "Launch modded" being enabled when no game path is set
    - Fixed the update modal not reopening after a manual installer is launched
    - Added a "Check for updates" button in Settings

## 0.2.3

- Update notifications now appear as a pop-up window with patch notes and an Update button
- Clicking "Later" closes the pop-up without doing anything
- While downloading an update, a thin progress bar appears at the bottom of the title bar instead of a banner
- When the update is ready to install, a "Restart & Install" button appears in the title bar

## 0.2.2

test data

## 0.2.1

- In-app update notifications — a banner appears when a new version is available
- Patch notes are shown directly in the app before you update
- Update banner can be dismissed if you don't want to update right now

## 0.2.0

- App version is now shown in the title bar
- Browse page shows stats (likes, downloads, views, last updated) for installed mods instead of just the version number
- Drag ghost image is now a mini card with the mod's thumbnail and name
- List auto-scrolls when dragging a mod near the top or bottom edge
- Fixed mod cards in the grid stretching to inconsistent heights
- Fixed User-Agent header sending a static version instead of the real one
- Added a 15-second timeout to modworkshop API requests
- Fixed window focus triggering multiple rapid refresh calls

## 0.1.1

Add updater

## 0.1.0

Initial release

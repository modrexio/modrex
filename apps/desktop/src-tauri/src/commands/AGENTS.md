# Backend commands (`src-tauri/src/commands/`)

Paths are relative to `apps/desktop`. The detail behind each file lives in `.agents/rules/`. Read
the matching section before changing one of these:

| Changing                                                                                                                                       | Read                                  |
| ---------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------- |
| `settings.rs`, `api.rs`, `domain.rs`, `download.rs`, `updater.rs`, `on_open_update.rs`, `thumbnails.rs`, `news.rs`, `storage.rs`, `discord.rs` | `.agents/rules/backend-services.md`   |
| `loaders.rs`, `ue4ss.rs`, `superblt.rs`, `mods/ue4ss_modstxt.rs`                                                                               | `.agents/rules/loaders.md`            |
| `mod_index.rs`, `sources.rs`, or how a mod is recognized                                                                                       | `.agents/rules/mod-identification.md` |
| `analytics.rs`                                                                                                                                 | `.agents/rules/analytics.md`          |
| Anything that behaves differently for one game                                                                                                 | `.agents/rules/games.md`              |

`startup.rs` is described in `apps/desktop/AGENTS.md`. A file with no section explains itself in its
own comments.

These rules apply to every command:

- Sync Tauri commands run on the main thread and freeze the window while they block. Make anything
  that touches a disk scan, a subprocess or detection `async`, and run it through `spawn_blocking`.
  A few older loader and storage commands are still sync. Do not copy them.
- Run detection subprocesses through `run_bounded`, which kills a hung child. It suits only commands
  that print a line or two, because it reads the output after they exit. Any other spawn of a
  console program on Windows needs `.creation_flags(0x08000000)`, or release builds flash a console
  window that debug builds never show.
- ModWorkshop allows 90 requests a minute per IP across all endpoints. Read from it through
  `api_get`, `api_get_as` or `get_json` in `api.rs`, which add the rate limiting, retries, timeout
  and required `User-Agent`. `http_client()` alone adds none of these, so any request that uses it
  directly must set its own timeout and `User-Agent`.
- Listing and detail are separate contracts in `domain.rs`. Never fill a version or download missing
  from a summary with an empty placeholder, because an empty version means something else.
- An unknown game id or loader id is a hard error. Never fall back to a default game.
- Read per-game settings through `game_settings`. A path and its launcher name one store's copy
  together, so never write one without the other.
- A `settings.json` that fails to parse is replaced by defaults, and only a copy keeps the game
  paths. Give each new field `#[serde(default)]`, and make an unknown value readable rather than an
  error.
- `update_settings` fails when the change was not saved. Return that error to the user, and use
  `log_unsaved` only for a change they can carry on without.
- Write files the app reads back to a temporary name, then rename.
- Pass every thumbnail filename through `is_safe_thumb_filename`, and every protocol path through
  `sanitize_thumb_filename`, before touching the disk.

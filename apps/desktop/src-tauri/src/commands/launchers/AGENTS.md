# Launchers (`src-tauri/src/commands/launchers/`)

Paths are relative to `apps/desktop`. Read the matching section of `.agents/rules/launchers.md`
before changing a file here, and "Launching without mods" in `.agents/rules/games.md` before
changing how mods are set aside.

- Two stores' copies of one game share no files, and each has its own mods and `.modrex.json`.
  Choosing the wrong copy makes the installed list read as empty. `plan_resolution` decides which
  copy is used. Never reintroduce a first-hit-wins detection order.
- Never re-derive a launcher the user chose. Marker files are not universal, so a missing one proves
  nothing.
- `is_installation` answers whether the game is here, and every recognition site uses it.
  `resolve_executable` answers what to spawn, and only launching uses it.
- Scan only the drives from `fixed_drive_roots`. A disconnected network drive froze startup.
- Query Steam's install path only through the cached helper in `steam.rs`.
- A normal launch first restores mods set aside by an earlier launch without mods, for every target.
  Restoring also reads the `legacy_backup` folder of older releases, so go through
  `set_aside_locations`, or those users' mods stay stranded.

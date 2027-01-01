# Mods engine (`src-tauri/src/commands/mods/`)

Paths are relative to `apps/desktop`. Before changing a file here, read its section in
`.agents/rules/mods-engine.md`. For recognizing mods, read `.agents/rules/mod-identification.md`.
For one game's behavior, including `.pdmod`, Unreal plugins, Crime Boss and cleanup of temporary
files, read `.agents/rules/games.md`. A file with no section explains itself in its own comments.

A mistake against these rules loses or corrupts a user's mods:

- Take `lock_game_state` before any read, change and write of a game's `.modrex.json`, or a parallel
  command silently drops the change. Take it after the resource lock, never before, and never hold
  it across a network download.
- Write state only through `save_state`, which renames a finished file into place.
- Route every extracted path through `safe_dest`. RAR writes by internal name, so its entry names
  are checked before extraction.
- Clean up a staged artifact handed to an install only through its `CleanupPlan`. The Crime Boss
  skeleton sits directly in the system temp folder, so removing its parent would wipe that folder.
- Bundles, host mod packs and games that share the native Paks folder each need their own branch
  before any path is touched. A bundle's folder is the game folder itself, and an unknown location
  tag silently resolves to the primary target.
- Get folders from `mods_dir` and `disabled_dir`, and a mod's target from `cfg.mod_target(m)`. Never
  join `mods_subpath` yourself, since the store and the installed UE4SS can move it.
- Apply a priority prefix only when `priority_prefix_enabled()` says the target uses one.
- Turn a mod on or off only through `enable_mod_op` and `disable_mod_op`. For UE4SS mods and Crime
  Boss ModKit mods, moving the files alone changes nothing in the game.
- Rename installed mods and folders only through `Moves`, which carries companion files along and
  rolls back on failure.
- A replacing install removes the old record, never a sibling entry from the same archive. Do that
  removal in the command, not inside `install_mod_from_path`.
- `InstalledMod.id` is opaque and its sign means nothing. The sign of `file_id` does: a negative one
  is a ModWorkshop link, not a file. A mod has a catalog link when `remote_id` is set, which is
  separate from knowing what the mod is. Set a catalog link only through `attach_catalog` or
  `from_catalog`, which record the evidence too.
- Equal hashes do not prove the same installation, because unrelated Unreal mods ship identical stub
  paks. Uninstall deletes the filename a record holds, so moving a record to the wrong file deletes
  another mod.
- `hashable_file_for_mod_dir` must pick the same file as `chooseMarker` in `apps/indexer`. Both sides
  test against `apps/indexer/marker-contract.json`, so change them together. The order of
  `entry_markers` in a game package is part of the same contract, and that file has no case for it.
- Modrex never writes a host mod's own settings to activate a pack.

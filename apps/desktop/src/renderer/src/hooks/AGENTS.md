# Hooks (`src/renderer/src/hooks/`)

Paths are relative to `apps/desktop`. Each hook's own comments explain its internals.

## What an installed mod is

`installedUtils.ts` answers three separate questions. Mixing them up is the bug the split prevents:

- `isIdentified` asks whether Modrex knows what the mod is, even with no catalog entry.
- `hasCatalogLink` asks whether a catalog can be queried for it. Thumbnails, update checks,
  reinstall and the detail page all need this one, so use it unless you mean the question above.
- `identityKey` is the grouping key.

`InstalledMod.id` is a local key. Take real ids from `remoteId`, through `modworkshopRemoteIds` or
`detailNavArgs`. Use `uid` for dragging and per-file commands.

- `normalizeModScopes` is for rendering only. Never pass its result to a command.
- "Unidentified" in the Health Check means Modrex could not work out what the mod is. It does not
  mean the mod is missing from ModWorkshop.

## Updates

- `updatePolicy.ts` alone decides whether a mod has an update, per mod and not per file. The order
  matters: a Nexus replacement chain wins even at the same version, then bytes Rust marked
  `outdated`, then a version comparison that never offers an older page version. A remote version
  that is not freshly known is never an update.
- `resolveUpdateTarget` in `updatePolicy.ts` decides what an update installs. For a ModWorkshop mod
  it never opens the mod page or a browser.
- A mod whose download is a link, or whose author closed it to mod managers, is never offered.

## Loaders

After installing a loader, read its presence again instead of assuming success. It can be on disk
and still unusable. Nexus mods carry no ModWorkshop dependencies, so `NexusBrowsePage` has no
dependency check.

## Thumbnails

For small and full images, `useThumbnail` races the disk cache against the CDN. A card always waits
for its resized local copy. Never swap `src` after the CDN image may have painted, because the
webview loads it again and flickers. Consumers must render a placeholder for a null `src`. The size
to request is set by the policy in the `thumbnails.rs` section of
`.agents/rules/backend-services.md`.

## Drag and drop

Reordering runs on pointer events. `dragDropEnabled` in `tauri.conf.json` must stay on, since it is
the only way to receive the paths of dropped files, and it disables HTML5 drag in the webview.

- Drag images are built outside React, so style them with CSS variables, not Tailwind classes.
- A mod with a `location` cannot be dragged into or across app folders. Both the hover computation
  and the apply step check this, so change them together.

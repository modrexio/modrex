# Components (`src/renderer/src/components/`)

Paths are relative to `apps/desktop`.

## Dialogs

- Build every modal on `Dialog.tsx`. Never hand-roll a `fixed inset-0` overlay or call
  createPortal.
- Portaled content does not inherit the app's text color, so its root needs `text-text`.
- A dialog that can lead to an install choice must step aside while `useInstallChoiceOpen()` is
  true. Otherwise its Radix focus trap blocks the prompt.
- In `StorageSettings.tsx`, every clear and reset goes through its one shared confirm dialog. Nothing
  there may delete on a single click.

## Browse and news

- Results from ModWorkshop and Nexus are never merged into one list (owner decision, explained in
  `SourceSelect.tsx`).
- News uses the same numbered pages as Browse on purpose, not infinite scroll.
- Render small mod thumbnails with `SmallModThumbnail`, which blurs adult Nexus images.

## Installed page

- There is no combined view of all locations, because load order, app folders and the open folder
  action only mean something within one location.
- Shared state comes from `InstalledContext.tsx`. Read it there instead of adding props.
- `InstalledRow.tsx` is the only reader of that context for a row and passes values to a memoized
  `InstalledModItem`. A new per-row input must go into both the props and the memo comparison, or
  the row shows stale data.
- A group counts as enabled when any of its files is enabled.
- `ManageFilesModal` groups by the real `folderId` from raw `installed`, not by the normalized list
  the page renders.
- In `HealthCheckModal`, bulk actions stay in the fixed footer, and a reinstall never closes the
  dialog, since failures are reported there.

## Mod detail page

- `error` hides the whole page, so set it only when the mod itself failed to load. A files or links
  failure must not set it. An install failure goes to `installError`, a banner beside the content.
- "Got it" in the dependency warning only dismisses it. The user clicks Install again. This is
  intentional.
- User avatars load straight from `AVATAR_BASE_URL`. They are the one image that skips the disk
  cache, which serves mod images only.
- In the Downloads tab, a Nexus file row starts `startNexusDownload`, never a direct install.

## Archive picker

`ZipPickerModal.tsx` handles every archive with more than one installable entry. Updates call its
exported `computeAutoUpdateSelection` and `installZipPickerEntries` without showing it, and ask only
when the earlier selection does not match exactly.

- Entries install one at a time, and `api.discardStagedArchive` runs once after the last one.
- Identify entries by position. Two can share a display name.
- A fresh install starts with everything selected, except on shared Paks targets, where nothing is.
- App folders are created from the archive's own folders, except for shared Paks, when
  `payload.targetTag` is set (another target's mods cannot sit in the primary target's folders), when
  `entryTags` span several targets, and for Crime Boss pak entries, where the backend builds its own
  folder skeleton and a recreated wrapper would nest it twice.
- Pass each entry's own `entryTags` element as its location for a mixed archive, and
  `payload.targetTag` otherwise.

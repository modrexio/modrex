# Renderer (`src/renderer/src/`)

Paths are relative to `apps/desktop`. Comments beside the code hold the reasons for one module's
behavior. This file holds the rules that span modules.

## IPC and data

- `api.ts` is the only file that talks to the backend. Never edit the generated
  `src/shared/bindings.ts`, and never import it elsewhere.
- Mod data from commands is assigned to the types in `src/shared/types.ts` without a cast, so a
  drifted shape fails to compile. Do not add a cast to silence that. A few other calls still cast,
  so a drifted shape there compiles.
- Every game-scoped call takes a required game id. Pass `activeGame`, never a literal such as
  `'pd3'` or `853`, and read other per-game values from `GAMES[activeGame]`. That catalog is
  generated from the Rust packages, so the renderer needs no entry for a new game beyond its cover
  art in `WelcomeScreen.tsx`.
- `ModSummary` is a list entry with no authoritative version or default download. `Mod` is the full
  detail. Read detail-only fields only from a loaded `Mod`.
- Which sources and loaders a game has comes from `sources.ts` and `loaders.ts`, which mirror the
  Rust registries and load once at startup. Bind them in the game package, not here.

## Caches

| Data                                   | Use                                                                | Never                                         |
| -------------------------------------- | ------------------------------------------------------------------ | --------------------------------------------- |
| ModWorkshop detail and files           | `getCachedMod`, `getCachedModFiles`, `getCachedModLinks`           | `api.getMod` and the matching list calls      |
| Nexus detail and files                 | `nexusModCache.ts`, keyed by game because Nexus ids repeat         | `modCache.ts`                                 |
| Installed-mod display data             | the separate installed metadata cache in `modCache.ts`             | treating it as full detail                    |
| ModWorkshop versions for update checks | `modVersions.ts`                                                   | a version from display data                   |
| Images                                 | `getLocalImage`, or `getCachedThumbnailUrl` for a synchronous look | `api.getThumbnail`, or a bare CDN image URL   |
| Browse pages                           | `browseCache.ts`, with `workshopId` as the first argument          | a key without the game, which mixes two games |

- Only a fresh `known` version may be compared for an update. An omitted id and an empty version
  string mean different things and must stay apart.
- Background requests share ModWorkshop's rate limit with what the user is waiting for. Await
  `waitForForegroundClear()` before sending one.
- In `gameData.ts`, undefined means still loading. It never means a missing game or an empty
  library.
- localStorage keys are `modrex:<key>` for the app and
  `` `modrex:${GAMES[activeGame].storageKey}:<key>` `` for one game.

## App and workspace lifetime

- `App.tsx` owns settings, startup, updates and the route. `GameWorkspace.tsx` mounts for one game
  and unmounts on return to the picker. Global routes never mount a workspace.
- Panes stay mounted across tab switches and are only hidden, so a hidden page's effects still run.
- State that must outlive a workspace lives outside it: `gameData.ts`, `gameLaunch.ts` (a pending
  launch or vanilla restore survives unmounting) and `FileDropInstall.tsx`.
- A dropped file captures its game, path and installed files when it lands, and every follow-up
  prompt uses that captured target, not the current one.

## Installing

A new place that starts an install must:

1. Check `isUnsupportedFormat` from `formatCheck.ts` against the destination game when the user
   picks a mod or file to download.
2. Handle every variant of the typed `InstallOutcome`. Catalog flows await `requestInstallChoice`. A
   row that cannot offer the choice, such as a dependency, calls `rejectInstallPrompt`, which also
   discards the staged archive. Local drops use `handleInstallOutcome` in `installSentinels.ts`,
   whose required handlers turn a missed prompt into a compile error.

The archive picker's rules are in `src/renderer/src/components/AGENTS.md`.

## Strings

All visible text lives in `src/renderer/src/i18n/en.json` and is read with the typed `t(key, vars)`.
Never hardcode a string.

- Call `t()` inside a component, usually through `useMemo`. A module-scope call never reacts to a
  language switch, and lint catches only some of them.
- A language switch remounts the pages through `key={locale}`. State that must survive it belongs
  above the remounted subtree.
- `locales.ts` discovers locale files at build time, and only English is in the startup bundle. Any
  new entry point must await `initializeLocale()` before its first translated render.

## Styling

Lint enforces semantic color tokens inside `className`, named motion tokens, `Dialog` over browser
prompts, and `api.openExternal` over raw links. It does not enforce these:

- Semantic color tokens in `cva()` calls and class constants.
- Use `components/ui/Button.tsx` for every button, with layout classes in `className`.
- Use the existing `Dialog`, `Select`, `Tooltip` and `Toggle` components instead of new ones. Give
  an icon-only button a `Tooltip`, never a `title` attribute.
- A page with a title row uses `TITLE_ROW_MIN_H` from `components/pageHeader.ts`.
- Build conditional class names with `cn()` from `lib/cn.ts`.
- Platform icons in `assets/icons/` are imported with `?react` and use `fill="currentColor"`. The
  root `README.md` shows the same files, so check it after changing one.

Mod text needs the right renderer, because each source has its own markup:

- ModWorkshop: `ModworkshopMarkup`, with `legacy` when `ModSummary.legacy_markup` is set.
- Nexus: `NexusDescription`, since its descriptions are BBCode.
- Everything else, such as release notes: `MarkdownContent`. Never call markdown-it directly.

## Tests

Tests use the Vitest API but run on `bun test`. The default environment is `node`. A component test
opts into a DOM with `// @vitest-environment happy-dom` at the top of the file, so do not change the
global default. Tests never reach the network.

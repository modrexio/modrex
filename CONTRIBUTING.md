# Contributing to Modrex

Thanks for taking the time to contribute! Every bug report, suggestion, and pull request helps make Modrex better for the whole community.

If you want to improve an existing translation or add a language, use the dedicated
[translation guide](docs/contributing/translating.md). It does not require the development setup below.

To review the desktop interface in a browser, use the [app preview guide](docs/contributing/preview.md).

## Development setup

The workspace runs on [Bun](https://bun.sh). Install the version named by `packageManager` in
the root `package.json`, then run every command below from the repository root.

Scripts run as `bun <script>`, except `bun run build` and `bun run test`: plain `bun build` and
`bun test` start Bun's own bundler and test runner instead of these scripts.

| Command                 | Description                                     |
| ----------------------- | ----------------------------------------------- |
| `bun install`           | Install dependencies                            |
| `bun dev`               | Start every app that has a dev server           |
| `bun dev:desktop`       | Start only the desktop app                      |
| `bun dev:site`          | Start only the website                          |
| `bun dev:preview`       | Start the desktop interface in a browser        |
| `bun dev:socials`       | Start the socials page                          |
| `bun run build`         | Production build                                |
| `bun typecheck`         | Type-check with Bun and Astro                   |
| `bun format`            | Format all files through Bun                    |
| `bun lint`              | Lint every app                                  |
| `bun run test`          | Run the tests of every app                      |
| `bun checks`            | Run the full CI gate locally                    |
| `bun generate-licenses` | Regenerate apps/desktop/THIRD_PARTY_LICENSES.md |

`bun dev` shows one log at a time. Pick a server in the sidebar with the mouse, the arrow keys or its
number, and scroll with the wheel. To select text with the mouse, hold Shift, or Option
in some macOS terminals.

`bun dev:desktop` and `bun dev:preview` use the same port, so run one at a time.

An app joins `bun dev`, `bun run test` and `bun lint` by having a `dev`, `test` or `lint` script in
its own `package.json`. A second dev server in the same app joins as `dev:<name>`.

`bun checks` is the one to run before opening a pull request: it runs everything CI does
(formatting, lint, typecheck, tests, and the consistency checks below) in one pass.

Bun runs the fast default checks for the desktop, indexer and repository tooling. Microsoft
TypeScript 7 is installed alongside it for direct compiler checks and its native language server.
Installing TypeScript 7 does not change Bun's checker. The site keeps TypeScript 6 for Astro
checking. Each workspace resolves its own compiler dependency.

TypeScript 7 includes a native language server. In VS Code, use the
[TypeScript 7 extension](https://marketplace.visualstudio.com/items?itemName=TypeScriptTeam.native-preview)
for desktop and indexer work, and the Astro extension for website work. Other editors can start
the installed server with `bun run tsc --lsp --stdio` from the repository root. The native server
does not replace Astro's TypeScript 6 language tooling.

VS Code recommends both extensions when you open the repository, and the workspace settings point
each one at the compiler the repository pins. Accept the TypeScript 7 extension's prompt to use
the workspace version, and run **Astro: Select TypeScript Version** once to pick the workspace
version for Astro. The TypeScript 7 extension is published only on the Visual Studio Marketplace,
so editors that install from Open VSX cannot get it.

Website formatting uses Bun with Prettier delegation for Astro files.

## Tech stack

Tauri v2 · React · Tailwind CSS · Lucide · TypeScript

## Before committing

Pre-commit hooks run automatically via Husky:

- **`bun format:check`** - run `bun format` to fix formatting failures
- **`bun lint`** - run `bun lint:fix` to fix lint failures
- **`check-commands`** - see Backend commands below
- **`commit-msg`** - enforces the commit message format (see Commit style below)

When a desktop dependency file is staged, the hook also regenerates
`apps/desktop/THIRD_PARTY_LICENSES.md` and
stages it for you (this takes about 15 seconds). You can run it yourself with
`bun generate-licenses`. CI enforces it via the `check-licenses` job, so the build fails
if that file is out of date.

## Backend commands

`apps/desktop/src/shared/bindings.ts` is generated from the Rust command registry, not
written by hand.
Editing it directly will be overwritten and CI fails if it is stale.

If you add, rename, or change the signature of a `#[tauri::command]`:

1. Register it in `ipc_builder()` in `apps/desktop/src-tauri/src/lib.rs`
2. Regenerate the bindings: `cd apps/desktop/src-tauri && cargo test` (any test run does it)
3. Call it from `apps/desktop/src/renderer/src/api.ts`, which is the only renderer file allowed to
   touch the IPC layer

`bun check-commands` enforces all of that: a command registered but never called, called
but never registered, stale bindings, or an `invoke` outside `api.ts` each fail the check.

## Code style

Formatting and lint are automated: `bun format` and `bun lint:fix` fix most issues.
The rules below are the ones tooling cannot check for you.

Code: keep the happy path flat, use guard clauses for invalid cases, validate at
boundaries, and skip speculative abstractions. The full policy lives in the Code style
section of `AGENTS.md`, a plain markdown file that doubles as the instruction set the
repo's AI tooling loads, so human and AI contributions are reviewed against the same rules.

Comments:

- Explain why, not what. Delete anything that repeats the code.
- Default shape is one to four lines: the constraint, and what breaks without it.
- Plain sentences, plain ASCII. No backticks around identifiers, no em dashes, no
  semicolons or arrows chaining clauses. Write save_state, not `save_state`.
- No history. A comment describes the present code. Words like "previously" and
  "no longer" belong in the commit message.
- Longer blocks are reserved for file formats, algorithm provenance, reference
  implementations, and security assumptions. Those are load-bearing, leave them intact.

## Commit style

Follow [Conventional Commits](https://www.conventionalcommits.org/): `type(scope): subject`.
Common types: `feat`, `fix`, `perf`, `refactor`, `test`, `docs`, `chore`.

## Submitting changes

Open a pull request against `main`. Run `bun checks` first, it runs the same gate CI does.

## Games, sources and loaders

A supported game is one directory holding a `package.toml` under
`apps/desktop/src-tauri/src/games/`. The desktop build script reads every directory there, so
no other desktop file lists the games and there is no registry to add one to. It parses and validates
each manifest before the crate compiles, which makes `cargo test` inside `apps/desktop/src-tauri`
the authoritative check. That same run rewrites the generated TypeScript catalog, and CI fails
when the committed copy is stale.

The manifests use TOML 1.1 multiline inline tables. Taplo 0.9 and other TOML 1.0 tools report
false syntax errors on that syntax, so do not run an incompatible TOML formatter over
`apps/desktop/src-tauri/src/games/*/package.toml`.

| What you are adding                                              | Start at                                                                 |
| ---------------------------------------------------------------- | ------------------------------------------------------------------------ |
| A game that fits mechanisms Modrex already has                   | [docs/contributing/adding-a-game.md](docs/contributing/adding-a-game.md) |
| A binding to an existing source, loader, storefront or decoder   | [docs/contributing/integrations.md](docs/contributing/integrations.md)   |
| A source, loader, storefront or decoder Modrex does not have yet | [docs/contributing/integrations.md](docs/contributing/integrations.md)   |
| A manifest field you need to look up                             | [docs/reference/game-package.md](docs/reference/game-package.md)         |

[docs/architecture/game-packages.md](docs/architecture/game-packages.md) explains how discovery,
the typed contract and the generated artifacts fit together. `docs/README.md` routes the rest.

## Translations

English is the source language for product development:

- Feature and bug-fix contributions add or change source strings in
  `apps/desktop/src/renderer/src/i18n/en.json`. Do not add unmarked English copies to non-English
  files. Translators can use `bun i18n:create <locale>` for a new language or
  `bun i18n:fill <locale>` for an existing language when they want marked source text for IDE
  editing.
- Keep translation-only pull requests focused when practical. Developers may include relevant
  human-written translations with a product change.
- Missing translated keys are valid and fall back to English in the app.

AI agents must not create or update non-English translations unless the user explicitly requests
translation for specific named locales.

The translator-focused workflow, optional commands, locale rules, and new-language steps are in
[translation guide](docs/contributing/translating.md). Local tooling is optional; CI can perform validation without
Bun, application dependencies, Rust, Tauri, or launching Modrex.

### Who owns what

| Actor                | Owns                                                                                          |
| -------------------- | --------------------------------------------------------------------------------------------- |
| Product contributor  | English source strings in `en.json`, and nothing else about translation                       |
| Language contributor | Translated text and explicit review decisions                                                 |
| CI                   | Whether the tree is valid translation data, judged against Git history                        |
| Bot                  | Mechanical `!` and `?` markers, contributor attribution, the README table and the status SVGs |

Changing English alone is a complete change. CI does not ask a product contributor to touch
another locale, and it does not ask a language contributor to regenerate a badge. The
translation-status workflow performs every mechanical update after the change reaches `main`,
and verifies its own output before committing, so derived files may lag briefly in between.

Maintainers can verify or regenerate the README translation table and per-locale status SVGs:

| Command                       | Description                                                                                |
| ----------------------------- | ------------------------------------------------------------------------------------------ |
| `bun i18n:presentation-check` | Exit non-zero when the README translation table or a status SVG is stale, without writing. |
| `bun i18n:presentation-write` | Materialize the README translation table and status SVGs from current locale state.        |
| `bun i18n:check-sync`         | Exit non-zero when derived locale markers are stale. The bot's check, not a contributor's. |

Locale files remain the source for language discovery and coverage.

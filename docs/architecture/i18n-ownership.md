# Translation ownership

Modrex's translation tooling is [lexmit](https://github.com/ShulhaOleh/lexmit). Its
[ownership guide](https://github.com/ShulhaOleh/lexmit/blob/main/docs/ownership.md) defines the
three states, who may change what, and which check answers which question. This page covers how
Modrex wires it in.

## Wiring

- `lexmit.config.json` at the repository root names the locale folder, the README, the status
  images, the contributors file and the audited history baseline.
- The `@shulha/lexmit` dependency in `apps/desktop/package.json` is the one version pin. Every
  `bun i18n:*` script runs the `lexmit` command it installs, so translators run `bun install`
  first.
- The renderer imports `@shulha/lexmit/runtime` to turn stored values into displayed text and to
  name languages, so the app and the README table agree.
- `.github/workflows/translation-status.yml` calls lexmit's reusable workflow, which installs the
  version pinned in `apps/desktop/package.json`. It pushes with the `MAIN_PUSH_KEY` deploy key,
  because the main ruleset can exempt that key but not the workflow token.
- CI runs `bun run i18n:check-readonly` with full history, and the pre-commit hook runs
  `bun run i18n:check-staged`.

## Upgrading lexmit

The workflow tag must name the same version as the dependency, which `bun run check-lexmit`
enforces in CI. The `lexmit` group in `.github/dependabot.yml` bumps both in one pull request. To
upgrade by hand, change both, run `bun install`, then `bun run i18n:check-readonly`. A new
version can change the README table, which the bot rewrites after the change reaches `main`.

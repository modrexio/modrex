# Modrex site

Marketing and documentation site for [Modrex](https://github.com/modrexio/modrex) at [modrex.net](https://modrex.net). Built with Astro 6, deployed automatically to Cloudflare Pages on every push to `main`.

## Development

Run these from the repository root:

```bash
bun install
bun dev:site        # Start dev server at localhost:4321
bun site:build      # Static build to apps/site/dist/
bun site:typecheck  # Type-check .astro and .ts files
bun site:lint       # Lint scripts and .astro frontmatter
bun site:test       # Run the site tests once
bun format          # Format every app
```

## Stack

Astro 6 · Tailwind CSS v4 · Cloudflare Pages

## Structure

```
src/pages/         ← routes
src/components/    ← Astro components
src/content/docs/  ← MDX documentation pages
src/lib/           ← Build-time data fetching (GitHub Releases API, mod index stats)
functions/         ← Cloudflare Pages Functions (analytics proxy at /api/collect)
```

## Deployment

Cloudflare Pages deploys automatically on every push to `main` — no manual step needed. The `functions/` directory is picked up by Cloudflare's own build step alongside the static output.

## Socials

`bun dev:socials`, run from the repository root, serves the directory at `/`. Inside `apps/site`, `bun build-socials` writes the static site to `socials/dist/`.

Deploy `socials.modrex.net` as its own Pages project from this repository.

| Cloudflare Pages setting  | Value                                                                            |
| ------------------------- | -------------------------------------------------------------------------------- |
| Root directory            | `apps/site/socials`                                                              |
| Build command             | `bun install --cwd ../../.. --frozen-lockfile && bun run --cwd .. build-socials` |
| Build output directory    | `dist`                                                                           |
| `SKIP_DEPENDENCY_INSTALL` | `1`                                                                              |

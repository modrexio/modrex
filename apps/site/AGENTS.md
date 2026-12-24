# Marketing and documentation site

Astro site with static output, deployed on **Cloudflare Pages** on every push to `main`. `/docs/*`
is rendered by Starlight, configured entirely in `astro.config.mts`. Every other page uses
`BaseLayout`. A GitHub Pages or Jekyll failure in CI can be ignored.

## Pages Functions

`functions/` is the one part that is not static. Cloudflare builds it alongside the site from the
file path (`functions/api/collect.ts` serves `/api/collect`), outside Astro and `bun run build`.
Each file's comments hold its design and the reasons behind it. Read them before editing.

- `api/collect.ts` relays the desktop app's analytics to GA4. The other half is
  `apps/desktop/src-tauri/src/commands/analytics.rs`. It needs the `MODREX_GA_API_SECRET` Pages
  secret, and `MODREX_GA_MEASUREMENT_ID` restricts it to one property.
- `api/downloads.ts` serves the README's download badge.
- `install.sh.ts` serves `modrex.net/install.sh`, implementing the "Worker integration" contract in
  the README of `modrexio/mget`. That README owns the config schema, so do not add a field list
  here. Every failure must stay a valid shell script that exits 1, because users pipe it into `sh`.
- `GITHUB_TOKEN` is an optional Pages variable shared by the functions and the build. Without it,
  requests share GitHub's 60 per hour limit with other Cloudflare tenants.

Inside `apps/site`, `bun typecheck` does not cover this directory, so run `bun typecheck:functions`
as well. The root `bun typecheck` runs both. To run the functions locally:

```bash
bun run build && bunx wrangler pages dev dist
curl -fsSL http://localhost:8788/install.sh | sh -n   # syntax check only, installs nothing
```

## Release and index data

- Release data is fetched at build time and falls back to `null`, so `Nav`, `Hero` and
  `DownloadSection` must all handle a missing release. `Changelog.astro` gets an empty array.
- The recognized-mod count is rendered at build time, then refreshed in the browser by
  `Features.astro` from the R2 manifest. Never download a SQLite shard for it, in the build or in
  the browser. The refresh depends on a CORS rule set on the R2 bucket in the Cloudflare dashboard,
  which allows `GET` from `https://modrex.net`, and on `connect-src` in `public/_headers` once that
  policy stops being report-only.

## Styling

- Colors come only from the tokens in `src/styles/tokens/colors.css`. Never use Tailwind's own
  palette classes (`zinc-*`, `red-*`).
- `modrexCodeTheme` in `astro.config.mts` repeats token hex values because Shiki cannot read CSS
  variables. The browser theme color in `BaseLayout.astro`, `astro.config.mts` and
  `public/site.webmanifest`, and both sketches, repeat `--color-surface` the same way. Update them
  together.
- Docs pages never load `global.css`. `starlight.css` repeats the `.wrap` and `.btn-lg` rules the
  shared `Nav` needs, so keep the two in step.
- MDX content cannot receive a parent component's scoped styles. Use `:global()` or `starlight.css`.
- The nav switches to the hamburger at `50rem` to match Starlight's sidebar breakpoint, so docs and
  marketing pages change together.
- Icons come from `lucide`, not `lucide-react`: `createIcons` in the component's script and
  `<i data-lucide="name">` in the markup. Set `display: block` on both `i` and `svg`.

## Downloads and OS detection

A build is offered only once its platform is recognized, never by default. The markup starts
neutral: hero buttons hidden, nav buttons linking to the download section, every download secondary.

Change detection only in `src/lib/os-detect.ts`. `Hero.astro` and `DownloadSection.astro` print the
source of `detectPlatform()` into an inline script that must run before first paint, so the function
must stay self-contained, with no imports and no outside names.

## Analytics and consent

GA4 runs under Consent Mode v2, denied by default, and only `CookieBanner.astro` may grant it. GA4
and the banner exist on `BaseLayout` pages only. Docs pages load neither.

## SEO

- For search engines, the domain is repeated in `astro.config.mts` (`site` and the homepage match in
  the sitemap `serialize`), `public/robots.txt`, the JSON-LD in `src/pages/index.astro`, and the
  `Organization` blocks in `BaseLayout.astro` and `starlight/Head.astro`. They must all match. When
  changing the domain, search for `modrex.net` too, since links and the install command also use it.
- Docs pages never render `BaseLayout`, so site-wide head tags and the `Organization` block exist
  twice: there, and in the Starlight `head` array and `Head` override.
- Never point `og:image` at a raw screenshot. Use `getOgImage()`.
- `set:html` on a script tag needs `is:inline`.

## Images

- Screenshots are imported from `src/assets/screenshots/`, never served from `public/`, so Astro can
  emit AVIF and WebP.
- The first hero screenshot is the site's LCP element. Do not add a `<link rel="preload">` for it: a
  preload without matching `imagesrcset` and `imagesizes` downloads the image twice.
- Nothing is drawn over the hero screenshot. Its controls stay outside the frame.
- `Features.astro` crops the same screenshots by source pixels. Check every `crop()` rectangle after
  retaking them.

## Feature sketches

`src/lib/sketches/` holds p5.js sketches written by the project's designer. Keep each file's
structure as they wrote it (palette, helpers, setup and draw, artwork), so a new export from the p5
editor can be diffed against it. Only typing and site integration may differ.

p5 is LGPL-2.1. It must stay an unmodified npm dependency loaded as its own chunk, never patched here
or merged into a site bundle, and `public/licenses/p5/` must name the shipped version.

## Docs pages

- The "Games" and "Concepts" sidebar groups are generated from their directories. Any other page
  needs an entry in the `sidebar` array.
- Starlight renders the `h1` from `title` and the lead paragraph from `description`. Do not repeat
  them in the body.
- Game tables and facts come from `src/data/docsGames.ts`. Change game data there, never in MDX.
- Import every custom component at the top of the MDX file that uses it. Write images as
  self-closing `<img />`, since a bare `<img>` is an MDX parse error.
- `SupportBadge` loads its image from `img.shields.io` on purpose, and the CSP allows that host.

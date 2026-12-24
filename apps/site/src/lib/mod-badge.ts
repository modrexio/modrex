import { GAME_IDS, GAMES } from '@modrex/games'

export type Format = 'Markdown' | 'BBCode' | 'HTML' | 'Link'

export interface ModLink {
    source: BadgeSource
    /** Only for sources whose mod ids repeat across games. */
    game: { id: string; name: string } | null
    mod: string
    landingPath: string
    landing: string
    deepLink: string
    original: string
}

interface BadgeSource {
    id: string
    name: string
    /** The snippet format this site's own mod descriptions take. */
    format: Format
    /** Reads one of this site's mod page URLs, or null when the URL is not one. */
    fromUrl(url: URL): ModLink | 'unsupported-game' | null
    /** Rebuilds a link from the modrex.net/open query it produced. */
    fromQuery(game: string | null, mod: string | null): ModLink | null
    /** Asks the site about a mod, for sites with a public API. Throws when unreachable. */
    lookup?(mod: string): Promise<ModLookup>
}

export type ModLookup =
    | { kind: 'found'; name: string; game: string }
    | { kind: 'unsupported-game'; name: string }
    | { kind: 'missing' }

const nexusGames = GAME_IDS.flatMap((id) => {
    const { name, nexusDomain } = GAMES[id]
    return nexusDomain ? [{ id, name, nexusDomain }] : []
})

// The desktop app reads the id as a u32 and refuses anything larger, see open_mod.rs.
function validModId(mod: string | null | undefined): mod is string {
    return !!mod && /^[1-9]\d*$/.test(mod) && Number(mod) <= 0xffffffff
}

// The query and the modrex:// path carry the game only for sources that need one, the same
// shapes open_mod.rs parses.
function modLink(
    source: BadgeSource,
    game: ModLink['game'],
    mod: string,
    original: string
): ModLink {
    const query = new URLSearchParams({ source: source.id, ...(game && { game: game.id }), mod })
    const path = [source.id, ...(game ? [game.id] : []), mod].join('/')
    return {
        source,
        game,
        mod,
        landingPath: `/open?${query}`,
        landing: `https://modrex.net/open?${query}`,
        deepLink: `modrex://mod/${path}`,
        original,
    }
}

function onHost(url: URL, host: string) {
    return url.hostname === host || url.hostname === `www.${host}`
}

// The generator and the landing page read the supported sites only from this list. The
// desktop app parses the same link shapes in open_mod.rs and opens them in its own source
// pages, so a new site needs both.
export const badgeSources: BadgeSource[] = [
    {
        // ModWorkshop ids are unique across the site, so its links carry no game and both
        // this site and the app look the game up.
        id: 'modworkshop',
        name: 'ModWorkshop',
        format: 'Markdown',
        fromUrl(url) {
            const match = onHost(url, 'modworkshop.net')
                ? /^\/mod\/(\d+)\/?$/.exec(url.pathname)
                : null
            return match && validModId(match[1]) ? this.fromQuery(null, match[1]) : null
        },
        fromQuery(game, mod) {
            if (game !== null || !validModId(mod)) return null
            return modLink(this, null, mod, `https://modworkshop.net/mod/${mod}`)
        },
        async lookup(mod) {
            const response = await fetch(`https://api.modworkshop.net/mods/${mod}`)
            // The statuses the app's api.rs also reads as a mod that is not available.
            if ([403, 404, 410].includes(response.status)) return { kind: 'missing' }
            if (!response.ok) throw new Error(`ModWorkshop answered ${response.status}`)
            const body: unknown = await response.json()
            const { name, game_id: workshopGame } = (body ?? {}) as Record<string, unknown>
            if (typeof name !== 'string' || typeof workshopGame !== 'number') {
                throw new Error(`ModWorkshop mod ${mod} has no name or game id`)
            }
            const id = GAME_IDS.find((gameId) => GAMES[gameId].workshopId === workshopGame)
            return id
                ? { kind: 'found', name, game: GAMES[id].name }
                : { kind: 'unsupported-game', name }
        },
    },
    {
        // Nexus ids are unique only within one game, so its links name the game.
        id: 'nexus',
        name: 'Nexus Mods',
        format: 'BBCode',
        fromUrl(url) {
            const match = onHost(url, 'nexusmods.com')
                ? /^\/([a-z0-9-]+)\/mods\/(\d+)\/?$/i.exec(url.pathname)
                : null
            if (!match || !validModId(match[2])) return null
            const game = nexusGames.find((entry) => entry.nexusDomain === match[1]!.toLowerCase())
            return game ? this.fromQuery(game.id, match[2]) : 'unsupported-game'
        },
        fromQuery(gameId, mod) {
            const game = nexusGames.find((entry) => entry.id === gameId)
            if (!game || !validModId(mod)) return null
            const original = `https://www.nexusmods.com/${game.nexusDomain}/mods/${mod}`
            return modLink(this, { id: game.id, name: game.name }, mod, original)
        },
    },
]

export const siteNames = new Intl.ListFormat('en', { type: 'disjunction' }).format(
    badgeSources.map((source) => source.name)
)

/** Shown until a link is pasted. In the markup too, so the form keeps its height when the script starts. */
export const emptyInputHint = 'Open your mod page and copy the link from the address bar.'

export function parseModQuery(params: URLSearchParams) {
    const single = (key: string) => {
        const values = params.getAll(key)
        return values.length === 1 ? values[0]! : null
    }
    if (params.getAll('game').length > 1) return null
    const source = badgeSources.find((entry) => entry.id === single('source'))
    return source ? source.fromQuery(single('game'), single('mod')) : null
}

export type InputProblem = 'empty' | 'unsupported-game' | 'invalid'

/** Reads a pasted mod page URL from any supported site. */
export function parseModInput(input: string): { link: ModLink } | { problem: InputProblem } {
    const value = input.trim()
    if (!value) return { problem: 'empty' }
    const url = parseUrl(/^[a-z][a-z0-9+.-]*:/i.test(value) ? value : `https://${value}`)
    if (!url || (url.protocol !== 'https:' && url.protocol !== 'http:')) {
        return { problem: 'invalid' }
    }
    for (const source of badgeSources) {
        const read = source.fromUrl(url)
        if (read === 'unsupported-game') return { problem: read }
        if (read) return { link: read }
    }
    return { problem: 'invalid' }
}

function parseUrl(value: string) {
    try {
        return new URL(value)
    } catch {
        return null
    }
}

export function badgeSnippets(landing: string): Record<Format, string> {
    const badge = 'https://modrex.net/badge.svg'
    const png = 'https://modrex.net/badge.png'
    return {
        Markdown: `[![Open in Modrex](${badge})](${landing})`,
        BBCode: `[url=${landing}][img]${png}[/img][/url]`,
        HTML: `<a href="${landing.replaceAll('&', '&amp;')}"><img src="${badge}" width="159" height="36" alt="Open in Modrex"></a>`,
        Link: landing,
    }
}

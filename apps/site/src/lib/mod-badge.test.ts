import { afterEach, describe, expect, it, vi } from 'vitest'
import { badgeSnippets, badgeSources, parseModInput, parseModQuery, siteNames } from './mod-badge'

function linkFrom(input: string) {
    const parsed = parseModInput(input)
    if (!('link' in parsed)) throw new Error(`no link: ${parsed.problem}`)
    return parsed.link
}

describe('mod badge links', () => {
    it('builds ModWorkshop links without a game, since its ids are unique site wide', () => {
        const link = linkFrom(' https://modworkshop.net/mod/12345 ')
        expect(link.landing).toBe('https://modrex.net/open?source=modworkshop&mod=12345')
        expect(link.landingPath).toBe('/open?source=modworkshop&mod=12345')
        expect(parseModQuery(new URL(link.landing).searchParams)).toMatchObject({
            game: null,
            deepLink: 'modrex://mod/modworkshop/12345',
            original: 'https://modworkshop.net/mod/12345',
        })
    })

    it('builds Nexus links with their game and ignores unrelated query parameters', () => {
        const params = new URLSearchParams('mod=1&source=nexus&game=cp2077&utm_source=github')
        expect(parseModQuery(params)).toMatchObject({
            deepLink: 'modrex://mod/nexus/cp2077/1',
            original: 'https://www.nexusmods.com/cyberpunk2077/mods/1',
        })
    })

    it.each([
        '',
        'source=nexus&mod=1',
        'source=modworkshop',
        'source=modworkshop&game=pd3&mod=1',
        'game=cb&source=nexus',
        'game=unknown&source=nexus&mod=1',
        'game=constructor&source=nexus&mod=1',
        'game=pd2&source=other&mod=1',
        'game=raid&source=nexus&mod=1',
        'game=pd3&game=pd2&source=nexus&mod=1',
        'game=cb&source=nexus&source=modworkshop&mod=1',
        'source=modworkshop&mod=1&mod=2',
    ])('rejects missing, unsupported or ambiguous targets in %s', (query) => {
        expect(parseModQuery(new URLSearchParams(query))).toBeNull()
    })

    it.each([
        '',
        '0',
        '-1',
        '+1',
        '1.5',
        '1e3',
        '0x10',
        ' 1',
        '1/2',
        '1?x',
        '4294967296',
        '9007199254740993',
    ])('rejects invalid mod ID "%s"', (mod) => {
        expect(parseModQuery(new URLSearchParams({ source: 'modworkshop', mod }))).toBeNull()
        expect(parseModQuery(new URLSearchParams({ game: 'pd3', source: 'nexus', mod }))).toBeNull()
    })
})

describe('badge generator', () => {
    it.each([
        'https://modworkshop.net/mod/123',
        'https://modworkshop.net/mod/123/?tab=files#comments',
        'http://www.modworkshop.net/mod/123',
        'modworkshop.net/mod/123',
    ])('reads the ModWorkshop mod from %s', (url) => {
        expect(linkFrom(url).deepLink).toBe('modrex://mod/modworkshop/123')
    })

    it.each([
        'https://www.nexusmods.com/readyornot/mods/456?tab=files&file_id=12',
        'nexusmods.com/ReadyOrNot/mods/456/',
    ])('reads the Nexus game and mod from %s', (url) => {
        expect(linkFrom(url).deepLink).toBe('modrex://mod/nexus/ron/456')
    })

    it('names the problem with an input', () => {
        expect(parseModInput('  ')).toEqual({ problem: 'empty' })
        expect(parseModInput('https://nexusmods.com/skyrim/mods/42')).toEqual({
            problem: 'unsupported-game',
        })
    })

    it.each([
        '42',
        'https://nexusmods.com/payday3/mods/0',
        'https://nexusmods.com/payday3/mods/42/files',
        'https://modworkshop.net/mod/3.5',
        'https://modworkshop.net.example.org/mod/42',
        'https://example.org/?next=https://modworkshop.net/mod/42',
        'javascript:modworkshop.net/mod/42',
        'https://exa mple.org',
    ])('rejects %s, which is not a supported mod page', (url) => {
        expect(parseModInput(url)).toEqual({ problem: 'invalid' })
    })

    it('reads back every link it builds, for each source', () => {
        for (const url of ['modworkshop.net/mod/7', 'nexusmods.com/payday3/mods/7']) {
            const link = linkFrom(url)
            expect(parseModQuery(new URL(link.landing).searchParams)).toEqual(link)
        }
        expect(badgeSources.map((source) => source.id)).toEqual(['modworkshop', 'nexus'])
        expect(siteNames).toBe('ModWorkshop or Nexus Mods')
    })

    it('embeds the shared badge and HTTPS landing link in each format', () => {
        const link = 'https://modrex.net/open?source=nexus&game=cb&mod=42'
        const badge = 'https://modrex.net/badge.svg'
        expect(badgeSnippets(link)).toEqual({
            Markdown: `[![Open in Modrex](${badge})](${link})`,
            HTML: `<a href="https://modrex.net/open?source=nexus&amp;game=cb&amp;mod=42"><img src="${badge}" width="159" height="36" alt="Open in Modrex"></a>`,
            BBCode: `[url=${link}][img]https://modrex.net/badge.png[/img][/url]`,
            Link: link,
        })
    })
})

describe('ModWorkshop lookup', () => {
    const workshop = badgeSources.find((source) => source.id === 'modworkshop')!
    const answer = (status: number, body?: unknown) =>
        vi.stubGlobal(
            'fetch',
            vi.fn(async () => new Response(JSON.stringify(body ?? {}), { status }))
        )
    afterEach(() => vi.unstubAllGlobals())

    it('names the mod and its Modrex game', async () => {
        answer(200, { name: 'PDML', game_id: 853 })
        await expect(workshop.lookup!('59255')).resolves.toEqual({
            kind: 'found',
            name: 'PDML',
            game: 'PAYDAY 3',
        })
    })

    it('refuses a mod for a game Modrex does not support', async () => {
        answer(200, { name: 'A mod', game_id: 881 })
        await expect(workshop.lookup!('59617')).resolves.toEqual({
            kind: 'unsupported-game',
            name: 'A mod',
        })
    })

    it.each([403, 404, 410])('reads %s as a missing mod', async (status) => {
        answer(status)
        await expect(workshop.lookup!('7')).resolves.toEqual({ kind: 'missing' })
    })

    it('fails on an unreachable site or a malformed answer', async () => {
        answer(503)
        await expect(workshop.lookup!('7')).rejects.toThrow('503')
        answer(200, { name: 'A mod', game_id: '853' })
        await expect(workshop.lookup!('7')).rejects.toThrow('no name or game id')
    })
})

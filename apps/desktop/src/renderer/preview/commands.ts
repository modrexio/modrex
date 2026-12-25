import { GAMES, isGameId, type GameId } from '@modrex/games'
import { commands as real } from '../../shared/bindings'
import type {
    FilePage,
    GameSettings_Serialize,
    LinkPage,
    LoaderInfo,
    LoaderPresence,
    ModDetail,
    ModFolderInfo,
    ModPage,
    NewsResult,
    SisrStatus,
    SourceInfo,
} from '../../shared/bindings'
import { installedFromWorkshop, library, simulateDownload } from './library'
import { previewState, remote } from './previewState'
import loaders from './fixtures/loaders.json'
import sources from './fixtures/sources.json'
import * as resourceFixtures from './resourceFixtures'

type Commands = typeof real

type ModRecord = { detail: ModDetail; files: FilePage; links: LinkPage }

type GameFixtures = {
    modFolders: ModFolderInfo[]
    mods: ModPage
    modRecords: Record<string, ModRecord>
    categories: unknown
    tags: unknown
    news: NewsResult | null
    withoutSmallVariant: Set<string>
}

// Rust's get_thumbnail falls back to the original when the CDN has no thumbnail_ file.
// The browser can only know that from what the catalog says about each image.
function withoutSmallVariant(mods: ModPage, records: Record<string, ModRecord>): Set<string> {
    const files = new Set<string>()
    const note = (image: { file: string; has_thumb: boolean | null } | null) => {
        if (image && image.has_thumb !== true) files.add(image.file)
    }
    for (const mod of mods.data) note(mod.thumbnail)
    for (const { detail } of Object.values(records)) {
        note(detail.thumbnail)
        note(detail.banner)
        detail.images.forEach(note)
    }
    return files
}

const STEAM_COMMON = 'C:\\Program Files (x86)\\Steam\\steamapps\\common'

const steamFolders: Record<GameId, string> = {
    pd3: 'PAYDAY 3',
    pd2: 'PAYDAY 2',
    pdth: 'PAYDAY The Heist',
    cb: 'Crime Boss Rockay City',
    raid: 'RAID World War II',
    ron: 'Ready Or Not',
    cp2077: 'Cyberpunk 2077',
}

const fixtures = new Map<GameId, Promise<GameFixtures>>()
const chosenIniLocations = new Map<GameId, string>()
const chosenGraphicsLocations = new Map<GameId, string>()
const graphicsFolders: Partial<Record<GameId, string>> = {
    pd2: 'PAYDAY 2',
    pdth: 'PAYDAY',
    raid: 'RAID WW2',
    ron: 'ReadyOrNot/Saved/Config/Windows',
}

function game(gameId: string): GameId {
    if (!isGameId(gameId)) throw new Error(`preview: unknown game ${gameId}`)
    return gameId
}

function gameForWorkshop(workshopId: number): GameId {
    const entry = Object.entries(GAMES).find(([, spec]) => spec.workshopId === workshopId)
    if (!entry) throw new Error(`preview: no game for modworkshop id ${workshopId}`)
    return entry[0] as GameId
}

function load(gameId: GameId): Promise<GameFixtures> {
    const cached = fixtures.get(gameId)
    if (cached) return cached
    const loading = Promise.all([
        import(`./fixtures/${gameId}/mod-folders.json`),
        import(`./fixtures/${gameId}/mods.json`),
        import(`./fixtures/${gameId}/mod-records.json`),
        import(`./fixtures/${gameId}/categories.json`),
        import(`./fixtures/${gameId}/tags.json`),
        GAMES[gameId].hasNews ? import(`./fixtures/${gameId}/news.json`) : null,
    ]).then(([modFolders, mods, modRecords, categories, tags, news]) => ({
        modFolders: modFolders.default,
        mods: mods.default,
        modRecords: modRecords.default,
        categories: categories.default,
        tags: tags.default,
        news: news?.default ?? null,
        withoutSmallVariant: withoutSmallVariant(mods.default, modRecords.default),
    }))
    fixtures.set(gameId, loading)
    return loading
}

async function modRecord(modId: number): Promise<ModRecord> {
    const loaded = [...fixtures.keys()]
    const rest = (Object.keys(GAMES) as GameId[]).filter((id) => !fixtures.has(id))
    for (const gameId of [...loaded, ...rest]) {
        const record = (await load(gameId)).modRecords[modId]
        if (record) return record
    }
    throw new Error(`preview: no fixture for mod ${modId}`)
}

async function news(gameId: string, page: number): Promise<NewsResult> {
    const result = (await load(game(gameId))).news
    if (!result) throw new Error(`preview: ${gameId} has no news feed`)
    if (page > 1) throw new Error(`preview: news page ${page} is not snapshotted`)
    return result
}

const gameSettings = new Map<GameId, GameSettings_Serialize>()

function settings(gameId: string): GameSettings_Serialize {
    const id = game(gameId)
    const existing = gameSettings.get(id)
    if (existing) return existing
    const created: GameSettings_Serialize = {
        gamePath: `${STEAM_COMMON}\\${steamFolders[id]}`,
        launcher: 'steam',
        installPinned: false,
        launchOptions: '',
        suppressCrashReporter: false,
        crimebossInstallMode: 'auto',
        configDirectories: [],
        loaders: {},
    }
    gameSettings.set(id, created)
    return created
}

function gamePath(gameId: string): string | null {
    return previewState.games === 'missing' ? null : settings(gameId).gamePath
}

const flatSettings = {
    dismissedDepsWarnings: [] as number[],
    skipFileopenlogWarning: false,
}

const sisr: SisrStatus = {
    supported: true,
    installed: false,
    running: false,
    setupComplete: false,
    autoLaunch: false,
}

const noLoader: LoaderPresence = {
    installed: false,
    modworkshopId: null,
    version: null,
    unrecognized: [],
}

const handlers = {
    inspectMovieResources: async (gameId) => {
        const id = game(gameId)
        const path = gamePath(gameId)
        if (!path) throw new Error('Choose a game folder before checking movies')
        const movies =
            previewState.library === 'resources'
                ? library(id)
                      .mods.filter((mod) => mod.deployment === 'movie')
                      .map((mod) => ({
                          path: `${path}/PreviewMovies/${mod.filename}`,
                          sha256: 'a'.repeat(64),
                          recognition: { status: 'unavailable' as const },
                      }))
                : []
        return { checkedAt: new Date().toISOString(), movies }
    },
    getResourceReview: async (handle) => resourceFixtures.getResourceReview(handle),
    cancelResourceReview: async (handle) => resourceFixtures.cancelResourceReview(handle),
    installReviewedResources: async (handle, selection) =>
        resourceFixtures.installResources(handle, selection),
    reviewResourceRecovery: async (gameId, uid) => {
        const path = gamePath(gameId)
        if (!path) throw new Error('Choose a game folder before reviewing resources')
        return resourceFixtures.reviewRecovery(game(gameId), uid, path)
    },
    cancelResourceRecovery: async (handle) => resourceFixtures.cancelRecovery(handle),
    keepCurrentResources: async (handle) => {
        resourceFixtures.keepCurrent(handle)
        return null
    },
    openResourceRecoveryFolder: async () => previewState.library === 'resources',
    getEngineIniLocation: async (gameId) => {
        const id = game(gameId)
        if (!gamePath(id)) throw new Error('Choose a game folder first')
        const path = chosenIniLocations.get(id)
        if (path) return { status: 'found', path }
        if (id === 'pd3')
            return {
                status: 'found',
                path: 'C:/Users/Preview/AppData/Local/PAYDAY3/Saved/Config/Windows/Engine.ini',
            }
        if (id === 'ron')
            return {
                status: 'found',
                path: 'C:/Users/Preview/AppData/Local/ReadyOrNot/Saved/Config/Windows/Engine.ini',
            }
        return { status: 'needsLocation' }
    },
    openEngineIni: async (gameId) => {
        if (!gamePath(gameId)) throw new Error('Choose a game folder first')
        return null
    },
    pickEngineIni: async (gameId) => {
        const path = gamePath(gameId)
        if (!path) throw new Error('Choose a game folder first')
        const configPath =
            game(gameId) === 'ron'
                ? 'C:/Users/Preview/AppData/Local/ReadyOrNot/Saved/Config/Windows/Engine.ini'
                : path + '/Saved/Config/Windows/Engine.ini'
        chosenIniLocations.set(game(gameId), configPath)
        return configPath
    },
    getGraphicsConfigLocation: async (gameId) => {
        const id = game(gameId)
        const declaration = GAMES[id].graphicsConfig
        if (!declaration) throw new Error(`preview: ${gameId} has no graphics configuration`)
        if (!gamePath(id)) throw new Error('Choose a game folder first')
        const chosen = chosenGraphicsLocations.get(id)
        if (chosen) return { status: 'found', path: chosen }
        const folder = graphicsFolders[id]
        if (!folder) return { status: 'needsLocation' }
        return {
            status: 'found',
            path: `C:/Users/Preview/AppData/Local/${folder}/${declaration.filename}`,
        }
    },
    openGraphicsConfig: async (gameId) => {
        const id = game(gameId)
        if (!GAMES[id].graphicsConfig)
            throw new Error(`preview: ${gameId} has no graphics configuration`)
        if (!gamePath(id)) throw new Error('Choose a game folder first')
        return null
    },
    pickGraphicsConfig: async (gameId) => {
        const id = game(gameId)
        const declaration = GAMES[id].graphicsConfig
        if (!declaration) throw new Error(`preview: ${gameId} has no graphics configuration`)
        const path = gamePath(id)
        if (!path) throw new Error('Choose a game folder first')
        const configPath = `${path}/${declaration.filename}`
        chosenGraphicsLocations.set(id, configPath)
        return configPath
    },
    reportStartupPhase: async () => null,
    waitForStartupGate: async () => null,
    skipStartupUpdate: async () => {},
    checkAfterStartupGate: async () => null,
    getAnalyticsConsent: async () => {
        if (previewState.onboarding === 'first-run') return 'unasked'
        if (previewState.onboarding === 'consent-updated') return 'outdated'
        return 'granted'
    },
    setAnalyticsLanguage: async () => {},
    setAnalyticsConsent: async () => null,
    trackEvent: async () => {},
    setDiscordPresenceEnabled: async () => {},
    updateDiscordPresence: async () => {},
    appUpdatesSupported: async () => true,
    checkForUpdate: async () => null,
    getUpdateChannel: async () => 'stable',
    setUpdateChannel: async () => null,
    installNightly: async () => false,
    configureGamePath: async () => true,
    getGameSettings: async (gameId) => ({ ...settings(gameId), gamePath: gamePath(gameId) }),
    getSettings: async () => flatSettings,
    setLaunchOptions: async (gameId, launchOptions) => {
        settings(gameId).launchOptions = launchOptions
        return null
    },
    setSuppressCrashReporter: async (gameId, suppress) => {
        settings(gameId).suppressCrashReporter = suppress
    },
    setCrimebossInstallMode: async (mode) => {
        settings('cb').crimebossInstallMode = mode
    },
    setSkipFileopenlogWarning: async (skip) => {
        flatSettings.skipFileopenlogWarning = skip
    },
    dismissDepsWarning: async (modId) => {
        flatSettings.dismissedDepsWarnings.push(modId)
    },
    getSisrStatus: async () => sisr,
    setAutoLaunchSisr: async (enabled) => {
        sisr.autoLaunch = enabled
        return null
    },
    detectedInstalls: async (gameId) => {
        const path = gamePath(gameId)
        return path ? [{ launcher: 'steam', gamePath: path }] : []
    },
    detectInstalledGames: async () => (previewState.games === 'missing' ? [] : Object.keys(GAMES)),
    getInstalled: async (gameId) => {
        const id = game(gameId)
        const lib = library(id)
        if (previewState.library !== 'empty' && !lib.seeded) {
            if (previewState.library === 'resources') resourceFixtures.seedResourceLibrary(id)
            else if (GAMES[id].workshopId !== undefined)
                lib.seed((await load(id)).modRecords, previewState.library)
            if (previewState.library === 'locations') {
                const tags = (await load(id)).modFolders.slice(1).map((f) => f.tag)
                const loaderIds = loaders.filter((l) => l.games.includes(id)).map((l) => l.id)
                lib.seedLocations(tags, loaderIds)
                resourceFixtures.seedResourceLibrary(id)
            }
        }
        return lib.response()
    },
    installMod: async (modId, fileId, _gamePath, folderId, gameId) => {
        await remote(`/mods/${modId}`)
        const { detail, files } = await modRecord(modId)
        const file =
            fileId === null
                ? (detail.download ?? files.data[0])
                : files.data.find((f) => f.id === fileId)
        if (!file) throw new Error(`preview: mod ${modId} has no download`)
        const downloadId = fileId === null ? `mod:${modId}` : `file:${modId}:${fileId}`
        await simulateDownload(game(gameId), downloadId, file.size)
        library(game(gameId)).install(installedFromWorkshop(detail, file, folderId))
        return 'installed'
    },
    installFile: async (
        modId,
        _modName,
        fileId,
        _downloadUrl,
        fileType,
        modVersion,
        _gamePath,
        gameId
    ) => {
        const { detail } = await modRecord(modId)
        const file = { id: fileId, version: modVersion, type: fileType, size: null }
        await simulateDownload(game(gameId), `file:${modId}:${fileId}`, file.size)
        library(game(gameId)).install(installedFromWorkshop(detail, file, null))
        return 'installed'
    },
    recordSuccessfulInstall: async () => {},
    uninstallMod: async (_gamePath, uid, gameId) => {
        library(game(gameId)).uninstall(uid)
        return null
    },
    enableMod: async (_gamePath, uid, gameId) => {
        library(game(gameId)).setEnabled(uid, true)
        return null
    },
    disableMod: async (_gamePath, uid, gameId) => {
        library(game(gameId)).setEnabled(uid, false)
        return null
    },
    moveCrimebossModTarget: async (_gamePath, uid) => {
        library('cb').toggleCrimeBossTarget(uid)
        return null
    },
    listProfiles: async (gameId) => library(game(gameId)).profileList(),
    createProfile: async (gameId, _gamePath, name, source) =>
        library(game(gameId)).createProfile(name, source),
    renameProfile: async (gameId, _gamePath, profileId, name) => {
        library(game(gameId)).renameProfile(profileId, name)
        return null
    },
    deleteProfile: async (gameId, _gamePath, profileId) => {
        library(game(gameId)).deleteProfile(profileId)
        return null
    },
    switchProfile: async (gameId, _gamePath, profileId) => {
        library(game(gameId)).switchProfile(profileId)
        return null
    },
    createFolder: async (_gamePath, displayName, parentId, gameId) =>
        library(game(gameId)).createFolder(displayName, parentId),
    renameFolder: async (_gamePath, folderId, displayName, gameId) => {
        library(game(gameId)).renameFolder(folderId, displayName)
        return null
    },
    deleteFolder: async (_gamePath, folderId, gameId) => {
        library(game(gameId)).deleteFolder(folderId)
        return null
    },
    moveFolder: async (_gamePath, folderId, targetParentId, gameId) => {
        library(game(gameId)).moveFolder(folderId, targetParentId)
        return null
    },
    moveToFolder: async (_gamePath, uid, targetFolderId, targetPosition, gameId) => {
        library(game(gameId)).moveToFolder(uid, targetFolderId, targetPosition)
        return null
    },
    reorderInFolder: async (_gamePath, folderId, orderedUids, gameId) => {
        library(game(gameId)).reorderInFolder(folderId, orderedUids)
        return null
    },
    reorderChildren: async (_gamePath, _parentId, items, gameId) => {
        library(game(gameId)).reorderChildren(items)
        return null
    },
    restoreMods: async () => null,
    listLoaders: async () => loaders as LoaderInfo[],
    listSources: async () => sources as SourceInfo[],
    checkLoader: async () => false,
    ue4ssPresence: async () => noLoader,
    listModFolders: async (gameId) => (await load(game(gameId))).modFolders,
    secretStoreAvailable: async () => true,
    nexusOauthSignedIn: async () => false,
    // No nxm link launches the preview, so nothing waits to be taken.
    takeEarlyNxmFailures: async () => [],
    takeEarlyNxmReviews: async () => [],
    takeEarlyOpenMod: async () => null,
    nexusOauthStart: async () => null,
    isGameRunning: async () => false,
    getGameLaunchStatus: async () => ({ running: false, pending: null }),
    cancelPendingGameLaunch: async () => null,
    listCategories: async (workshopId) => {
        await remote(`/games/${workshopId}/categories`)
        return (await load(gameForWorkshop(workshopId))).categories
    },
    listTags: async (workshopId) => {
        await remote(`/games/${workshopId}/tags`)
        return (await load(gameForWorkshop(workshopId))).tags
    },
    listMods: async (workshopId, params) => {
        await remote(`/games/${workshopId}/mods`)
        const fixture = await load(gameForWorkshop(workshopId))
        const page = fixture.mods
        const requestedPage = params?.page ?? 1
        if (requestedPage !== 1) {
            throw new Error(`preview: no fixture for mods page ${requestedPage}`)
        }
        const query = params?.query?.toLowerCase()
        const ids = params?.ids
        const categoryId = params?.category_id
        const includedTags = params?.tags
        const blockedTags = params?.block_tags
        const data = page.data.filter((mod) => {
            if (query && !mod.name.toLowerCase().includes(query)) return false
            if (ids && !ids.includes(mod.id)) return false
            if (categoryId != null && mod.category_id !== categoryId) return false
            if (!includedTags?.length && !blockedTags?.length) return true

            const record = fixture.modRecords[String(mod.id)]
            if (!record) throw new Error(`preview: no mod record for ${mod.id}`)
            const tags = new Set(record.detail.tags.map((tag) => tag.id))
            if (includedTags?.length && !includedTags.some((tag) => tags.has(tag))) return false
            if (blockedTags?.some((tag) => tags.has(tag))) return false
            return true
        })

        switch (params?.sort ?? 'bumped_at') {
            case 'bumped_at':
                data.sort((a, b) => Date.parse(b.bumped_at) - Date.parse(a.bumped_at))
                break
            case 'published_at':
                data.sort((a, b) => Date.parse(b.published_at) - Date.parse(a.published_at))
                break
            case 'downloads':
                data.sort((a, b) => b.downloads - a.downloads)
                break
            case 'likes':
                data.sort((a, b) => b.likes - a.likes)
                break
            case 'name':
                data.sort((a, b) => a.name.localeCompare(b.name))
                break
            default:
                throw new Error(`preview: unsupported mods sort ${params?.sort}`)
        }

        return {
            data,
            meta: { ...page.meta, current_page: 1, last_page: 1, total: data.length },
        }
    },
    getMod: async (id) => {
        await remote(`/mods/${id}`)
        return (await modRecord(id)).detail
    },
    listModFiles: async (modId) => {
        await remote(`/mods/${modId}/files`)
        return (await modRecord(modId)).files
    },
    listModLinks: async (modId) => {
        await remote(`/mods/${modId}/links`)
        return (await modRecord(modId)).links
    },
    fetchNews: async (gameId) => {
        await remote(`/news/${gameId}`)
        return news(gameId, 1)
    },
    refreshNews: async (gameId) => {
        await remote(`/news/${gameId}`)
        return news(gameId, 1)
    },
    fetchNewsPage: async (gameId, page) => {
        await remote(`/news/${gameId}/${page}`)
        return news(gameId, page)
    },
    getStorageUsage: async () => ({ thumbnails: 48_300_000, indexDb: 12_900_000, news: 210_000 }),
    listLeftoverFiles: async () => [],
    checkPluginInstalls: async () => ({ target: null, misplaced: [], rootDescriptor: null }),
    cancelDownload: async () => undefined,
    getThumbnail: async (filename, size) => {
        if (size === 'full' || size === 'card') return filename
        for (const loaded of await Promise.all(fixtures.values())) {
            if (loaded.withoutSmallVariant.has(filename)) return filename
        }
        return `thumbnail_${filename}`
    },
    shellOpenExternal: async (url) => {
        window.open(url, '_blank', 'noopener')
    },
} satisfies Partial<Commands>

const unhandled = Object.fromEntries(
    Object.keys(real).map((name) => [
        name,
        () => Promise.reject(new Error(`preview: no handler for command ${name}`)),
    ])
) as unknown as Commands

export const commands: Commands = { ...unhandled, ...handlers }

// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import type { ComponentProps } from 'react'
import type { InstallOutcome } from '../../../shared/bindings'
import type { Mod, ModFile } from '../../../shared/types'

const transport = vi.hoisted(() => ({
    events: new Map<string, Set<(event: { payload: unknown }) => void>>(),
    installFile: vi.fn(),
    installMod: vi.fn(),
    shellOpenExternal: vi.fn(),
    recordSuccessfulInstall: vi.fn(),
    refreshInstalled: vi.fn(),
    isNexusSignedIn: vi.fn(),
    getNexusMod: vi.fn(),
    getNexusFiles: vi.fn(),
    cachedLinks: [] as unknown[],
}))

vi.mock('@tauri-apps/api/event', () => ({
    listen: (name: string, callback: (event: { payload: unknown }) => void) => {
        const listeners = transport.events.get(name) ?? new Set()
        listeners.add(callback)
        transport.events.set(name, listeners)
        return Promise.resolve(() => listeners.delete(callback))
    },
}))
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))
vi.mock('../../../shared/bindings', () => ({
    commands: {
        takeEarlyNxmFailures: async () => [],
        nexusAccount: async () => ({ membership: 'free', name: null, avatar: null }),
        nexusOauthSignedIn: transport.isNexusSignedIn,
        installFile: transport.installFile,
        installMod: transport.installMod,
        shellOpenExternal: transport.shellOpenExternal,
        recordSuccessfulInstall: transport.recordSuccessfulInstall,
    },
}))
vi.mock('../gameData', () => ({ refreshInstalled: transport.refreshInstalled }))
vi.mock('../modCache', () => ({
    getModCacheEntry: () => ({ mod }),
    getFilesCacheEntry: () => ({ files: workshopFiles }),
    getLinksCacheEntry: () => ({ links: transport.cachedLinks }),
    getCachedMod: async () => mod,
    getCachedModFiles: async () => workshopFiles,
    getCachedModLinks: async () => [],
}))
vi.mock('../nexusModCache', () => ({
    getNexusModCacheEntry: () => ({ mod }),
    getNexusFilesCacheEntry: () => ({ files: nexusFiles }),
    getCachedNexusMod: transport.getNexusMod,
    getCachedNexusModFiles: transport.getNexusFiles,
}))
vi.mock('../sources', () => ({ nativeIdFor: () => 'readyornot' }))
vi.mock('../hooks/useThumbnail', () => ({ useThumbnail: () => null }))
vi.mock('@modrex/scrollbars', () => ({ overlayScrollbar: () => ({ destroy: () => {} }) }))
vi.mock('../../../../assets/icons/nexusmods.svg?react', () => ({ default: () => null }))

import { api } from '../api'
import { t } from '../i18n'
import { resetNexusSignInForTests } from '../hooks/useNexusSignIn'
import { finishInstall, getInstallOperations } from '../installState'
import { ModDetailPage } from './ModDetailPage'
import { TooltipProvider } from './Tooltip'

const mod: Mod = {
    id: 340,
    name: 'PMC Baker Company',
    desc: 'Mod description',
    short_desc: '',
    legacy_markup: false,
    downloads: 0,
    likes: 0,
    views: 0,
    published_at: '',
    bumped_at: '',
    category_id: 0,
    has_download: true,
    disable_mod_managers: null,
    download_type: null,
    thumbnail: null,
    user: { id: 1, name: 'Author', donation_url: null, avatar: null, avatar_has_thumb: null },
    version: '1.2.2',
    download: null,
    download_id: null,
    files_are_versions: false,
    changelog: null,
    instructions: null,
    license: null,
    repo_url: null,
    donation: null,
    banner: null,
    images: [],
    dependencies: [],
    instructs_template: null,
    tags: [],
    members: [],
}

const mainFile: ModFile = {
    id: 13,
    name: 'Main file',
    version: '1.2.2',
    size: 100,
    type: 'zip',
    download_url: 'https://example.test/main.zip',
    url: 'https://www.nexusmods.com/readyornot/mods/340?tab=files&file_id=13',
    image_id: null,
    desc: null,
    label: 'MAIN',
    downloads: null,
    created_at: null,
}
const workshopFiles = [mainFile, { ...mainFile, id: 14, name: 'Optional file' }]
const nexusFiles = workshopFiles.map((file) => ({ ...file, download_url: '' }))

function pending<T>() {
    let resolve!: (value: T) => void
    let reject!: (reason: string) => void
    const promise = new Promise<T>((accept, refuse) => {
        resolve = accept
        reject = refuse
    })
    return { promise, resolve, reject }
}

async function emit(name: string, payload: unknown) {
    await act(async () => {
        transport.events.get(name)?.forEach((listener) => listener({ payload }))
    })
}

function showPage(props: Partial<ComponentProps<typeof ModDetailPage>> = {}) {
    return render(
        <TooltipProvider>
            <ModDetailPage
                modId={mod.id}
                activeGame="ron"
                gamePath="C:/game"
                installed={[]}
                onBack={() => {}}
                onRefreshInstalled={async () => {}}
                {...props}
            />
        </TooltipProvider>
    )
}

function downloads() {
    fireEvent.mouseDown(screen.getByRole('tab', { name: 'Downloads (2)' }))
}

let stopObserving: () => void

beforeEach(() => {
    vi.clearAllMocks()
    transport.isNexusSignedIn.mockResolvedValue(true)
    transport.getNexusMod.mockResolvedValue(mod)
    transport.getNexusFiles.mockResolvedValue(nexusFiles)
    transport.shellOpenExternal.mockResolvedValue(undefined)
    transport.recordSuccessfulInstall.mockResolvedValue(undefined)
    transport.refreshInstalled.mockResolvedValue(undefined)
    transport.cachedLinks = []
    stopObserving = api.observeInstalls()
})

afterEach(() => {
    cleanup()
    resetNexusSignInForTests()
    stopObserving()
    for (const game of ['ron', 'pd3']) {
        for (const operation of getInstallOperations(game)) finishInstall(operation.id)
    }
    transport.events.clear()
})

describe('mod detail installation feedback', () => {
    it('keeps the Nexus header and file row synchronized across tab switches and installation', async () => {
        const page = showPage({ source: 'nexus' })
        downloads()
        fireEvent.click(screen.getAllByRole('button', { name: 'Download via Nexus' })[0]!)
        await waitFor(() => expect(transport.shellOpenExternal).toHaveBeenCalledTimes(1))
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: 'Waiting for browser...' })
                .disabled
        ).toBe(true)

        await emit('nxm:install-started', { gameId: 'ron', modId: mod.id, fileId: 13 })
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: 'Preparing...' }).disabled
        ).toBe(true)
        await emit('download:progress', {
            download_id: 'nxm:ron:340:13',
            game_id: 'ron',
            downloaded: 1,
            total: 100,
        })
        expect(screen.getAllByText('1%')).toHaveLength(2)
        expect(screen.getByRole<HTMLButtonElement>('button', { name: '1%' }).disabled).toBe(true)
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: 'Download via Nexus' }).disabled
        ).toBe(true)

        fireEvent.mouseDown(screen.getByRole('tab', { name: 'Description' }))
        expect(screen.getByRole('tab', { name: 'Description' }).getAttribute('data-state')).toBe(
            'active'
        )
        expect(screen.getByRole<HTMLButtonElement>('button', { name: '1%' }).disabled).toBe(true)
        downloads()
        expect(screen.getAllByText('1%')).toHaveLength(2)
        page.unmount()
        showPage({ source: 'nexus' })
        downloads()
        expect(screen.getAllByText('1%')).toHaveLength(2)
        await emit('download:finished', { download_id: 'nxm:ron:340:13', game_id: 'ron' })
        expect(screen.queryByText('1%')).toBeNull()
        expect(screen.getAllByText('Installing...')).toHaveLength(2)
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: 'Installing...' }).disabled
        ).toBe(true)

        const refresh = pending<void>()
        transport.refreshInstalled.mockReturnValueOnce(refresh.promise)
        await emit('nxm:install-complete', { gameId: 'ron', modId: mod.id, fileId: 13 })
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: 'Installing...' }).disabled
        ).toBe(true)
        await act(async () => refresh.resolve())
        expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Install' }).disabled).toBe(
            false
        )
        expect(screen.getAllByRole('button', { name: 'Download via Nexus' })).toHaveLength(2)
    })

    it('does not clear a Nexus download for another mod, another game or an invalid handoff', async () => {
        showPage({ source: 'nexus' })
        downloads()
        await act(() => api.requestNexusDownload('ron', mod.id, mainFile.url!, 13))
        await emit('nxm:install-started', { gameId: 'ron', modId: mod.id, fileId: 13 })
        await emit('download:progress', {
            download_id: 'nxm:ron:340:13',
            game_id: 'ron',
            downloaded: 1,
            total: 100,
        })
        for (const failure of [
            { gameId: 'ron', modId: 341, fileId: 13 },
            { gameId: 'pd3', modId: 340, fileId: 13 },
            { gameId: null, modId: null, fileId: null },
        ]) {
            await emit('nxm:install-failed', { ...failure, message: 'Unrelated failure' })
        }
        expect(screen.getAllByText('1%')).toHaveLength(2)
        expect(screen.queryByText('Unrelated failure')).toBeNull()

        await emit('nxm:install-failed', {
            gameId: 'ron',
            modId: mod.id,
            fileId: 13,
            message: 'Nexus download failed',
        })
        // The page banner shows it once, and the Downloads tab leaves it to the banner.
        expect(screen.getAllByText('Nexus download failed')).toHaveLength(1)
        expect(screen.queryByText('1%')).toBeNull()
        expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Install' }).disabled).toBe(
            false
        )
        expect(
            screen
                .getAllByRole<HTMLButtonElement>('button', { name: 'Download via Nexus' })
                .every((button) => !button.disabled)
        ).toBe(true)
    })

    it('shows a failed browser launch once', async () => {
        transport.shellOpenExternal.mockRejectedValueOnce(new Error('no browser configured'))
        showPage({ source: 'nexus' })
        downloads()
        fireEvent.click(screen.getAllByRole('button', { name: 'Download via Nexus' })[0]!)
        await waitFor(() => expect(screen.getByText('no browser configured')).toBeTruthy())
        expect(screen.getAllByText('no browser configured')).toHaveLength(1)
        expect(getInstallOperations('ron')).toHaveLength(0)
    })

    it('explains a Nexus failure that arrives after the download started', async () => {
        showPage({ source: 'nexus' })
        downloads()
        await act(() => api.requestNexusDownload('ron', mod.id, mainFile.url!, 13))
        await emit('nxm:install-started', { gameId: 'ron', modId: mod.id, fileId: 13 })
        await emit('nxm:install-failed', {
            gameId: 'ron',
            modId: mod.id,
            fileId: 13,
            message: 'nexus API 429 Too Many Requests: /games/readyornot/mods/340.json',
        })
        expect(
            screen.getAllByText(
                'Nexus Mods is limiting requests right now. Try again in a few minutes.'
            )
        ).toHaveLength(1)
        expect(screen.queryByText(/nexus API 429/)).toBeNull()
    })

    it('shows ModWorkshop file installation in the header and permits retry after failure', async () => {
        const install = pending<InstallOutcome>()
        transport.installFile.mockReturnValueOnce(install.promise)
        showPage({ activeGame: 'pd3' })
        downloads()
        fireEvent.click(screen.getAllByRole('button', { name: /^Install ZIP/ })[0]!)
        await waitFor(() => expect(transport.installFile).toHaveBeenCalledTimes(1))
        expect(
            screen
                .getAllByRole<HTMLButtonElement>('button', { name: 'Preparing...' })
                .every((button) => button.disabled)
        ).toBe(true)
        expect(
            screen.getByRole<HTMLButtonElement>('button', { name: /^Install ZIP/ }).disabled
        ).toBe(true)

        await emit('download:progress', {
            download_id: 'file:340:13',
            game_id: 'pd3',
            downloaded: 1,
            total: 100,
        })
        expect(screen.getAllByRole<HTMLButtonElement>('button', { name: '1%' })).toHaveLength(2)
        fireEvent.click(screen.getAllByRole('button', { name: '1%' })[0]!)
        expect(transport.installMod).not.toHaveBeenCalled()
        await emit('download:finished', { download_id: 'file:340:13', game_id: 'pd3' })
        expect(
            screen.getAllByRole<HTMLButtonElement>('button', { name: 'Installing...' })
        ).toHaveLength(2)

        await act(async () => install.reject('Archive install failed'))
        expect(screen.getAllByText('Archive install failed').length).toBeGreaterThan(0)
        expect(screen.queryByText('1%')).toBeNull()
        expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Install' }).disabled).toBe(
            false
        )

        const retry = pending<InstallOutcome>()
        transport.installFile.mockReturnValueOnce(retry.promise)
        fireEvent.click(screen.getAllByRole('button', { name: /^Install ZIP/ })[0]!)
        await waitFor(() => expect(transport.installFile).toHaveBeenCalledTimes(2))
        expect(screen.getAllByRole('button', { name: 'Preparing...' })).toHaveLength(2)
        expect(screen.queryByText('Archive install failed')).toBeNull()
        await act(async () => retry.resolve('installed'))
        expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Install' }).disabled).toBe(
            false
        )
    })
})

describe('Nexus detail sign-in', () => {
    it('shows the signed-out prompt and clears expiry guidance on deliberate sign-out', async () => {
        showPage({ source: 'nexus' })
        await screen.findByRole('tab', { name: 'Downloads (2)' })
        await emit('nexus-oauth:signed-out', null)
        expect(screen.getByRole('button', { name: t('settings.nexusAccount.signIn') })).toBeTruthy()
        expect(screen.queryByRole('tab', { name: 'Downloads (2)' })).toBeNull()
        await emit('nexus-oauth:expired', null)
        expect(screen.getByText(t('nexus.sessionExpiredHint'))).toBeTruthy()
        await emit('nexus-oauth:signed-out', null)
        expect(screen.queryByText(t('nexus.sessionExpiredHint'))).toBeNull()
        expect(transport.getNexusMod).toHaveBeenCalledTimes(1)
    })

    it('shows the signed-out prompt instead of the raw error and refetches on sign-in', async () => {
        transport.isNexusSignedIn.mockResolvedValue(false)
        transport.getNexusMod.mockRejectedValueOnce('nexus oauth: sign in required')
        showPage({ source: 'nexus' })
        await screen.findByRole('button', { name: t('settings.nexusAccount.signIn') })
        expect(screen.queryByText('nexus oauth: sign in required')).toBeNull()
        expect(transport.getNexusMod).toHaveBeenCalledTimes(1)
        await emit('nexus-oauth:signed-in', null)
        await screen.findByRole('tab', { name: 'Downloads (2)' })
        expect(screen.queryByRole('button', { name: t('settings.nexusAccount.signIn') })).toBeNull()
        expect(transport.getNexusMod).toHaveBeenCalledTimes(2)
    })

    it('keeps the newest detail when an earlier request answers last', async () => {
        const first = pending<Mod>()
        transport.getNexusMod.mockReturnValueOnce(first.promise)
        transport.getNexusMod.mockResolvedValueOnce({ ...mod, name: 'Current name' })
        showPage({ source: 'nexus' })
        await emit('nexus-oauth:signed-in', null)
        await screen.findAllByText('Current name')
        await act(async () => first.resolve({ ...mod, name: 'Outdated name' }))
        expect(screen.queryByText('Outdated name')).toBeNull()
        expect(screen.getAllByText('Current name').length).toBeGreaterThan(0)
    })

    it('keeps the newest file list when an earlier request answers last', async () => {
        const first = pending<ModFile[]>()
        transport.getNexusFiles.mockReturnValueOnce(first.promise)
        transport.getNexusFiles.mockResolvedValueOnce(nexusFiles.slice(0, 1))
        showPage({ source: 'nexus' })
        await emit('nexus-oauth:signed-in', null)
        await screen.findByRole('tab', { name: 'Downloads (1)' })
        await act(async () => first.resolve(nexusFiles))
        expect(screen.getByRole('tab', { name: 'Downloads (1)' })).toBeTruthy()
    })

    it('ignores ModWorkshop links cached under the same number as a Nexus mod', async () => {
        transport.cachedLinks = [{ id: 1, name: 'Workshop mirror', url: 'https://example.test' }]
        showPage({ source: 'nexus' })
        expect(await screen.findByRole('tab', { name: 'Downloads (2)' })).toBeTruthy()
    })

    it('shows the expired prompt and retains other errors when signed in', async () => {
        showPage({ source: 'nexus' })
        await screen.findByRole('tab', { name: 'Downloads (2)' })
        await emit('nexus-oauth:expired', null)
        expect(screen.getByText(t('nexus.sessionExpiredHint'))).toBeTruthy()
        expect(screen.getByRole('button', { name: t('nexusSession.signIn') })).toBeTruthy()
        transport.getNexusMod.mockRejectedValueOnce('Nexus is unavailable')
        await emit('nexus-oauth:signed-in', null)
        await screen.findByText('Nexus is unavailable')
    })
})

it('blurs a direct Nexus detail image without a server preview until reveal', async () => {
    const file = 'https://example.com/detail.jpg'
    transport.getNexusMod.mockResolvedValue({
        ...mod,
        adult_content: true,
        thumbnail: { file, has_thumb: null },
    })
    const { container } = showPage({ source: 'nexus' })
    const reveal = await screen.findByRole('button', { name: t('nexus.revealImage') })
    const image = container.querySelector(`img[src="${file}"]`)!
    expect(image.classList.contains('blur-xl')).toBe(true)
    fireEvent.click(reveal)
    expect(image.classList.contains('blur-xl')).toBe(false)
    expect(screen.queryByRole('button', { name: t('nexus.revealImage') })).toBeNull()
})

it.each([
    [true, true],
    [false, false],
])('blurs pictures in the description when adult_content is %s: %s', async (adult, blurred) => {
    const file = 'https://example.com/inline.jpg'
    transport.getNexusMod.mockResolvedValue({
        ...mod,
        adult_content: adult,
        desc: `[img]${file}[/img]`,
    })
    const { container } = showPage({ source: 'nexus' })
    await waitFor(() => expect(container.querySelector(`img[src="${file}"]`)).not.toBeNull())
    const image = container.querySelector(`img[src="${file}"]`)!
    expect(image.classList.contains('blur-xl')).toBe(blurred)
})

describe('Nexus detail extras', () => {
    const nexusMod: Mod = {
        ...mod,
        user: {
            ...mod.user,
            avatar: 'https://avatars.nexusmods.com/108159138/100',
        },
        tags: [{ id: 1075, name: "Modder's Resource", color: '' }],
        nexus_requirements: [
            { mod_id: 2380, name: 'RED4ext', url: null, other_game: false, notes: null },
            {
                mod_id: null,
                name: 'Wiki',
                url: 'https://wiki.example/x',
                other_game: false,
                notes: 'Read first',
            },
            { mod_id: null, name: 'Other game', url: null, other_game: true, notes: null },
            // An external page whose link Modrex refused names nothing else about itself.
            { mod_id: null, name: 'Refused link', url: null, other_game: false, notes: null },
        ],
    }

    it('shows the uploader avatar as given and tags without a color in neutral tones', async () => {
        transport.getNexusMod.mockResolvedValue(nexusMod)
        showPage({ source: 'nexus' })
        const tag = await screen.findByText("Modder's Resource")
        expect(tag.getAttribute('style')).toBeNull()
        expect(tag.className).toContain('text-text-muted')
        const avatar = screen.getByRole<HTMLImageElement>('img', { name: 'Author' })
        expect(avatar.getAttribute('src')).toBe('https://avatars.nexusmods.com/108159138/100')
    })

    it('lists requirements that open in Modrex, open their page, or only name the mod', async () => {
        transport.getNexusMod.mockResolvedValue(nexusMod)
        const onOpenDetail = vi.fn()
        const installed = [
            {
                uid: 'red4ext',
                installId: 'red4ext',
                id: -1,
                name: 'RED4ext',
                version: '1',
                filename: 'red4ext',
                enabled: true,
                installedAt: '',
                source: 'nexus',
                remoteId: '2380',
            },
        ]
        showPage({ source: 'nexus', onOpenDetail, installed })
        fireEvent.mouseDown(await screen.findByRole('tab', { name: t('detail.tabs.deps') }))
        expect(screen.getByText('RED4ext')).toBeTruthy()
        expect(screen.getByText(t('detail.deps.statusInstalled'))).toBeTruthy()
        expect(screen.getByText('Read first')).toBeTruthy()
        expect(screen.getAllByText(t('detail.deps.otherGame'))).toHaveLength(1)
        expect(screen.getByText('Refused link')).toBeTruthy()
        fireEvent.click(screen.getByRole('button', { name: t('detail.deps.openMod') }))
        expect(onOpenDetail).toHaveBeenCalledWith(2380, 'nexus')
        fireEvent.click(screen.getByRole('button', { name: t('common.openLink') }))
        expect(transport.shellOpenExternal).toHaveBeenCalledWith('https://wiki.example/x')
        expect(screen.getAllByRole('button', { name: t('common.openLink') })).toHaveLength(1)
    })
})

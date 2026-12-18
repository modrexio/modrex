// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import type { GameId } from '../../shared/types'
import type { OpenModRequest } from './api'

const mocks = vi.hoisted(() => ({
    findGamePath: vi.fn(),
    getInstalled: vi.fn(),
    log: vi.fn(),
    refresh: new Map<string, () => Promise<void>>(),
}))

vi.mock('./api', () => ({
    api: {
        listModFolders: async () => [],
        findGamePath: mocks.findGamePath,
        getInstalled: mocks.getInstalled,
        onNexusInstallComplete: () => () => {},
    },
}))
vi.mock('@tauri-apps/plugin-log', () => ({ error: mocks.log }))
vi.mock('./sources', () => ({
    sourcesForGame: () => [],
    hasSource: vi.fn(() => false),
}))
vi.mock('./i18n', () => ({ useLocale: () => 'en', t: (key: string) => key }))
vi.mock('./settingsCache', () => ({
    getSettingsCache: () => ({ settings: { launcher: 'steam' } }),
}))
vi.mock('./lib/analytics/useModIdentificationTracking', () => ({
    useModIdentificationTracking: () => {},
}))
vi.mock('./hooks/useAutoIdentifyNexusMods', () => ({
    useAutoIdentifyNexusMods: vi.fn(),
}))
vi.mock('./components/FileDropInstall', () => ({
    useFileDropTarget: () => {},
}))
vi.mock('./components/GameTopBar', () => ({ GameTopBar: () => null }))
vi.mock('./components/Sidebar', () => ({
    Sidebar: ({
        navigation,
    }: {
        navigation: { onViewChange: (view: 'installed' | 'news') => void }
    }) => (
        <>
            <button onClick={() => navigation.onViewChange('news')}>News</button>
            <button onClick={() => navigation.onViewChange('installed')}>Installed</button>
        </>
    ),
}))
vi.mock('./components/BrowsePage', () => ({ BrowsePage: () => null }))
vi.mock('./components/NexusBrowsePage', () => ({
    NexusBrowsePage: ({ isActive }: { isActive: boolean }) =>
        isActive ? <span>Nexus browse</span> : null,
}))
vi.mock('./components/NewsPage', () => ({
    NewsPage: () => <input aria-label="News state" />,
}))
vi.mock('./components/ModDetailPage', () => ({
    ModDetailPage: ({
        modId,
        source,
        onBack,
    }: {
        modId: number
        source?: 'nexus'
        onBack: () => void
    }) => (
        <button
            type="button"
            onClick={onBack}
        >{`Detail ${source ?? 'modworkshop'} ${modId}`}</button>
    ),
}))
vi.mock('./components/SettingsPage', () => ({ SettingsPage: () => null }))
vi.mock('./components/GameSettings', () => ({ GameSettings: () => null }))
vi.mock('./components/GameFolders', () => ({ GameFolders: () => null }))
vi.mock('./components/EngineIniSettings', () => ({
    EngineIniSettings: () => null,
}))
vi.mock('./components/GraphicsConfigSettings', () => ({
    GraphicsConfigSettings: () => null,
}))
vi.mock('./components/ResourceRecoveryDialog', () => ({
    ResourceRecoveryDialog: () => null,
}))
vi.mock('./components/InstalledPage', () => ({
    InstalledPage: ({
        activeGame,
        installedReady,
        onRefreshInstalled,
    }: {
        activeGame: GameId
        installedReady: boolean
        onRefreshInstalled: () => Promise<void>
    }) => {
        mocks.refresh.set(activeGame, onRefreshInstalled)
        return <span>{installedReady ? 'Installed list ready' : 'Installed list loading'}</span>
    },
}))

const installed = {
    mods: [],
    folders: [],
    modsHidden: false,
    stateUnreadable: false,
    stateNewer: false,
    resourceError: null,
    resourceRecoveryPending: false,
}

function deferred<T>() {
    let resolve!: (value: T) => void
    let reject!: (error: Error) => void
    const promise = new Promise<T>((resolvePromise, rejectPromise) => {
        resolve = resolvePromise
        reject = rejectPromise
    })
    return { promise, resolve, reject }
}

async function mountGame(
    activeGame: GameId = 'pd3',
    modLink: OpenModRequest | null = null,
    onModLinkOpened = vi.fn()
) {
    const { GameWorkspace } = await import('./GameWorkspace')
    const phase = vi.fn()
    const view = render(
        <GameWorkspace
            activeGame={activeGame}
            onShowWelcome={vi.fn()}
            settings={{
                analyticsConsent: false,
                onAnalyticsConsent: vi.fn(),
                discordPresenceEnabled: false,
                onDiscordPresenceEnabled: vi.fn(),
                appUpdatesSupported: true,
                updateChannel: 'stable',
                onUpdateChannel: vi.fn(),
            }}
            topBar={{}}
            banners={null}
            onStartupPhase={phase}
            modLink={modLink}
            onModLinkOpened={onModLinkOpened}
        />
    )
    return { ...view, phase }
}

beforeEach(() => {
    vi.resetModules()
    vi.resetAllMocks()
    mocks.refresh.clear()
    localStorage.clear()
    mocks.findGamePath.mockResolvedValue('C:/game')
    mocks.getInstalled.mockResolvedValue(installed)
})

afterEach(cleanup)

it('clears a failed initial scan after an explicit successful refresh', async () => {
    mocks.getInstalled.mockRejectedValueOnce(new Error('Steam update in progress'))
    await mountGame()
    await waitFor(() => expect(screen.getByRole('alert').textContent).toContain('Steam update'))
    expect(screen.getByText('Installed list loading')).toBeTruthy()

    await act(async () => mocks.refresh.get('pd3')!())

    expect(screen.queryByRole('alert')).toBeNull()
    expect(screen.getByText('Installed list ready')).toBeTruthy()
})

it('shows a failed explicit refresh and rejects the same error to its caller', async () => {
    await mountGame()
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    const error = new Error('Steam catalog missing')
    mocks.getInstalled.mockRejectedValueOnce(error)

    await act(async () => {
        await expect(mocks.refresh.get('pd3')!()).rejects.toBe(error)
    })

    expect(screen.getByRole('alert').textContent).toContain('Steam catalog missing')
    expect(screen.getByText('Installed list ready')).toBeTruthy()
})

it('does not let an older successful refresh clear a newer failure', async () => {
    const { phase } = await mountGame()
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    phase.mockClear()
    const older = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(older.promise)
    const pending = mocks.refresh.get('pd3')!()
    mocks.getInstalled.mockRejectedValueOnce(new Error('Newer catalog failure'))

    await act(async () => {
        await expect(mocks.refresh.get('pd3')!()).rejects.toThrow('Newer catalog failure')
        older.resolve(installed)
        await pending
    })

    expect(screen.getByRole('alert').textContent).toContain('Newer catalog failure')
    expect(phase.mock.calls).toEqual([['error']])
})

it('does not let an older failed refresh replace a newer success', async () => {
    const { phase } = await mountGame()
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    phase.mockClear()
    const older = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(older.promise)
    const pending = mocks.refresh.get('pd3')!()

    await act(async () => {
        await mocks.refresh.get('pd3')!()
        older.reject(new Error('Old catalog failure'))
        await expect(pending).rejects.toThrow('Old catalog failure')
    })

    expect(screen.queryByRole('alert')).toBeNull()
    expect(phase.mock.calls).toEqual([['ready']])
})

it('does not let an older mount scan clear a newer explicit failure', async () => {
    const initial = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(initial.promise)
    const { phase } = await mountGame()
    await waitFor(() => expect(mocks.getInstalled).toHaveBeenCalledOnce())
    mocks.getInstalled.mockRejectedValueOnce(new Error('Newer catalog failure'))

    await act(async () => {
        await expect(mocks.refresh.get('pd3')!()).rejects.toThrow('Newer catalog failure')
        initial.resolve(installed)
        await initial.promise
    })

    expect(screen.getByRole('alert').textContent).toContain('Newer catalog failure')
    expect(phase).not.toHaveBeenCalledWith('ready')
    expect(phase).toHaveBeenLastCalledWith('error')
})

it('does not let an older mount failure replace a newer explicit success', async () => {
    const initial = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(initial.promise)
    const { phase } = await mountGame()
    await waitFor(() => expect(mocks.getInstalled).toHaveBeenCalledOnce())

    await act(async () => {
        await mocks.refresh.get('pd3')!()
        initial.reject(new Error('Old catalog failure'))
        await expect(initial.promise).rejects.toThrow('Old catalog failure')
    })

    expect(screen.queryByRole('alert')).toBeNull()
    expect(phase).toHaveBeenLastCalledWith('ready')
    expect(phase).not.toHaveBeenCalledWith('error')
    expect(mocks.log).not.toHaveBeenCalled()
})

it('clears a scan failure when returning to Modrex triggers a successful focus refresh', async () => {
    mocks.getInstalled.mockRejectedValueOnce(new Error('Steam update in progress'))
    await mountGame()
    await waitFor(() => expect(screen.getByRole('alert')).toBeTruthy())

    fireEvent.focus(window)

    await waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
    expect(mocks.getInstalled).toHaveBeenCalledTimes(2)
})

it('ignores a closed workspace scan when another game is opened', async () => {
    const initial = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(initial.promise)
    const first = await mountGame('pd3')
    await waitFor(() => expect(mocks.getInstalled).toHaveBeenCalledOnce())
    first.unmount()
    const second = await mountGame('ron')
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())

    await act(async () => {
        initial.reject(new Error('Closed game catalog failure'))
        await expect(initial.promise).rejects.toThrow('Closed game catalog failure')
    })

    expect(screen.queryByRole('alert')).toBeNull()
    expect(first.phase).not.toHaveBeenCalledWith('error')
    expect(second.phase).toHaveBeenCalledWith('ready')
    expect(mocks.getInstalled.mock.calls.map(([gameId]) => gameId)).toEqual(['pd3', 'ron'])
})

it('refreshes a closed game cache without completing another workspace startup', async () => {
    const first = await mountGame('pd3')
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    const refreshClosedGame = mocks.refresh.get('pd3')!
    first.unmount()
    first.phase.mockClear()
    const pending = deferred<typeof installed>()
    mocks.getInstalled.mockReturnValueOnce(pending.promise)
    const second = await mountGame('ron')
    await waitFor(() => expect(mocks.getInstalled).toHaveBeenCalledTimes(2))
    const updated = { ...installed, modsHidden: true }
    mocks.getInstalled.mockResolvedValueOnce(updated)

    await act(async () => refreshClosedGame())

    const { getGameData } = await import('./gameData')
    expect(getGameData('pd3').installed).toEqual(updated)
    expect(first.phase).not.toHaveBeenCalled()
    expect(second.phase).not.toHaveBeenCalledWith('ready')
    expect(screen.queryByRole('alert')).toBeNull()
    await act(async () => {
        pending.resolve(installed)
        await pending.promise
    })
    expect(second.phase).toHaveBeenLastCalledWith('ready')
})

it('rejects a refresh invoked after unmount without reporting a closed workspace error', async () => {
    const first = await mountGame('pd3')
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    const refreshClosedGame = mocks.refresh.get('pd3')!
    first.unmount()
    first.phase.mockClear()
    const second = await mountGame('ron')
    await waitFor(() => expect(screen.getByText('Installed list ready')).toBeTruthy())
    second.phase.mockClear()
    const error = new Error('Closed game catalog failure')
    mocks.getInstalled.mockRejectedValueOnce(error)

    await act(async () => {
        await expect(refreshClosedGame()).rejects.toBe(error)
    })

    expect(first.phase).not.toHaveBeenCalled()
    expect(second.phase).not.toHaveBeenCalled()
    expect(screen.queryByRole('alert')).toBeNull()
})

it('mounts panes on first activation and retains their DOM after switching away', async () => {
    await mountGame()
    expect(screen.queryByLabelText('News state')).toBeNull()
    fireEvent.click(screen.getByText('News'))
    const news = screen.getByLabelText('News state') as HTMLInputElement
    fireEvent.change(news, { target: { value: 'retained' } })
    fireEvent.click(screen.getByText('Installed'))
    expect(screen.getByLabelText('News state')).toBe(news)
    expect(news.value).toBe('retained')
    expect(news.parentElement!.className).toContain('invisible')
    fireEvent.click(screen.getByText('News'))
    expect(screen.getByLabelText('News state')).toBe(news)
    expect(news.parentElement!.className).not.toContain('invisible')
})

it('runs background identification before Installed is opened', async () => {
    const { saveGameView } = await import('./navigation')
    saveGameView('pd3', 'news')
    await mountGame()
    const { useAutoIdentifyNexusMods } = await import('./hooks/useAutoIdentifyNexusMods')
    expect(screen.queryByText('Installed list ready')).toBeNull()
    expect(useAutoIdentifyNexusMods).toHaveBeenCalledWith(
        expect.objectContaining({ activeGame: 'pd3', installed: [] })
    )
})

it('opens the page a mod link names and reports it opened', async () => {
    const { hasSource } = await import('./sources')
    vi.mocked(hasSource).mockReturnValue(true)
    const opened = vi.fn()
    await mountGame('pd3', { gameId: 'pd3', source: 'nexus', modId: 42, detail: null }, opened)

    await waitFor(() => expect(screen.getByText('Detail nexus 42')).toBeTruthy())
    expect(opened).toHaveBeenCalledTimes(1)
    // Back from the page browses the site the mod came from, and the saved choice stays.
    fireEvent.click(screen.getByText('Detail nexus 42'))
    expect(await screen.findByText('Nexus browse')).toBeTruthy()
    expect(localStorage.getItem('modrex:pd3:browse-source')).toBeNull()
})

it('opens a modworkshop page from a mod link', async () => {
    await mountGame('pd3', {
        gameId: 'pd3',
        source: 'modworkshop',
        modId: 59255,
        detail: null,
    })

    await waitFor(() => expect(screen.getByText('Detail modworkshop 59255')).toBeTruthy())
})

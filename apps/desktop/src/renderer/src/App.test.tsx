// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import type { ReactNode } from 'react'
import { afterEach, beforeAll, beforeEach, expect, test, vi } from 'vitest'
import type { SourceInfo } from './api'

const mocks = vi.hoisted(() => ({
    sources: vi.fn(),
    path: vi.fn(),
    installed: vi.fn(),
    startup: vi.fn(),
    log: vi.fn(),
    consent: vi.fn(),
    setConsent: vi.fn(),
    language: vi.fn(),
    consentDialog: vi.fn(),
    policyDialog: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-log', () => ({ error: mocks.log }))
vi.mock('./loaders', () => ({
    loadLoaderRegistry: vi.fn().mockResolvedValue(undefined),
}))
vi.mock('./appVersion', () => ({ isNightlyBuild: false }))
vi.mock('./api', () => ({
    api: {
        listModFolders: async () => [],
        listSources: mocks.sources,
        findGamePath: mocks.path,
        getInstalled: mocks.installed,
        reportStartupPhase: mocks.startup,
        updateDiscordPresence: vi.fn().mockResolvedValue(undefined),
        getAnalyticsConsent: mocks.consent,
        appUpdatesSupported: vi.fn().mockResolvedValue(true),
        getUpdateChannel: vi.fn().mockResolvedValue('stable'),
        setAnalyticsConsent: mocks.setConsent,
        setAnalyticsLanguage: mocks.language,
        getGameSettings: vi.fn().mockResolvedValue({ launchOptions: '', launcher: 'steam' }),
        getDetectedInstalls: vi.fn().mockResolvedValue([]),
        windowIsMaximized: vi.fn().mockResolvedValue(false),
        windowStartResizeDragging: vi.fn().mockResolvedValue(undefined),
        onWindowResized: vi.fn(() => () => {}),
        onNxmInstallComplete: vi.fn(() => () => {}),
        onNexusInstallComplete: vi.fn(() => () => {}),
        observeInstalls: vi.fn(() => () => {}),
        onNxmResourceReview: vi.fn(() => () => {}),
        onOpenModLink: vi.fn(() => () => {}),
        openExternal: vi.fn(async () => {}),
        onUpdateAvailable: vi.fn(() => () => {}),
        onUpdateProgress: vi.fn(() => () => {}),
        onUpdateReady: vi.fn(() => () => {}),
        onSupportPromptEligible: vi.fn(() => () => {}),
        onNexusSessionExpired: vi.fn(() => () => {}),
        onNexusOAuthSignedIn: vi.fn(() => () => {}),
        onNexusSignedOut: vi.fn(() => () => {}),
        onNexusOAuthCallbackReceived: vi.fn(() => () => {}),
        onNexusOAuthFailed: vi.fn(() => () => {}),
    },
}))

vi.mock('./components/Tooltip', () => ({
    Tooltip: ({ children }: { children: ReactNode }) => children,
    TooltipProvider: ({ children }: { children: ReactNode }) => children,
}))
vi.mock('./components/FileDropInstall', () => ({
    FileDropInstall: ({ children }: { children: ReactNode }) => children,
    useFileDropTarget: vi.fn(),
}))
vi.mock('./components/Dialog', () => ({ Dialog: () => null }))
vi.mock('./components/ResourceInstallDialog', () => ({
    ResourceInstallDialog: () => null,
}))
vi.mock('./components/TelemetryConsentDialog', () => ({
    TelemetryConsentDialog: (props: unknown) => {
        mocks.consentDialog(props)
        return null
    },
}))
vi.mock('./components/TelemetryPolicyDialog', () => ({
    TelemetryPolicyDialog: (props: unknown) => {
        mocks.policyDialog(props)
        return null
    },
}))
vi.mock('./components/TopBar', () => ({ TopBar: () => null }))
vi.mock('./components/GameTopBar', () => ({ GameTopBar: () => null }))
vi.mock('./components/WelcomeScreen', () => ({
    WelcomeScreen: ({ onSelectGame }: { onSelectGame: (gameId: 'pd3') => void }) => (
        <div>
            <h1>Games</h1>
            <button onClick={() => onSelectGame('pd3')}>Select game</button>
        </div>
    ),
}))
vi.mock('./components/SettingsPage', () => ({
    SettingsPage: () => <h1>Global settings</h1>,
    saveSettingsTab: vi.fn(),
}))
vi.mock('./components/GameSettings', () => ({ GameSettings: () => null }))
vi.mock('./components/GameFolders', () => ({ GameFolders: () => null }))
vi.mock('./components/EngineIniSettings', () => ({
    EngineIniSettings: () => null,
}))
vi.mock('./components/GraphicsConfigSettings', () => ({
    GraphicsConfigSettings: () => null,
}))
vi.mock('./components/NewsPage', () => ({ NewsPage: () => null }))
vi.mock('./lib/analytics/useModIdentificationTracking', () => ({
    useModIdentificationTracking: vi.fn(),
}))
vi.mock('./components/InstalledPage', () => ({
    InstalledPage: ({ isActive }: { isActive: boolean }) => (
        <div data-testid="installed" data-active={isActive} />
    ),
}))
vi.mock('./components/BrowsePage', () => ({
    BrowsePage: ({
        isActive,
        onSourceChange,
    }: {
        isActive: boolean
        onSourceChange: (source: string) => void
    }) => (
        <div data-testid="modworkshop" data-active={isActive}>
            <button onClick={() => onSourceChange('nexus')}>Choose Nexus</button>
        </div>
    ),
}))
vi.mock('./components/ModDetailPage', () => ({
    ModDetailPage: ({ modId, source }: { modId: number; source?: 'nexus' }) => (
        <h1>{`Detail ${source ?? 'modworkshop'} ${modId}`}</h1>
    ),
}))
vi.mock('./components/NexusBrowsePage', () => ({
    NexusBrowsePage: ({
        isActive,
        onSourceChange,
    }: {
        isActive: boolean
        onSourceChange: (source: string) => void
    }) => (
        <div data-testid="nexus" data-active={isActive}>
            <button onClick={() => onSourceChange('modworkshop')}>Choose ModWorkshop</button>
        </div>
    ),
}))

const nexus: SourceInfo = {
    id: 'nexus',
    games: [{ gameId: 'pd3', nativeId: 'payday3' }],
}
const modworkshop: SourceInfo = {
    id: 'modworkshop',
    games: [{ gameId: 'pd3', nativeId: '853' }],
}

beforeEach(() => {
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Linux')
    vi.resetModules()
    vi.clearAllMocks()
    localStorage.clear()
    localStorage.setItem('modrex:scope', 'game')
    localStorage.setItem('modrex:active-game', 'pd3')
    mocks.sources.mockResolvedValue([modworkshop, nexus])
    mocks.path.mockResolvedValue('C:/Games/PAYDAY3')
    mocks.installed.mockResolvedValue({ mods: [], folders: [] })
    mocks.startup.mockResolvedValue(undefined)
    mocks.log.mockResolvedValue(undefined)
    mocks.consent.mockResolvedValue({ status: 'declined', agreedVersion: 0 })
    mocks.setConsent.mockResolvedValue(undefined)
    mocks.language.mockResolvedValue(undefined)
})

type DialogProps = { open: boolean; onChoice: (accepted: boolean) => void }

afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
})

// The first import transforms the whole App tree, which can outlast a test's time limit
// when the full suite loads at once. Each test still imports a fresh copy.
beforeAll(async () => {
    await import('./App')
}, 30_000)

async function mount() {
    const { default: App } = await import('./App')
    return render(<App />)
}

test('deliberate sign-out dismisses the expired Nexus session banner', async () => {
    await mount()
    await screen.findByTestId('modworkshop')
    const { api } = await import('./api')
    const { t } = await import('./i18n')
    act(() => vi.mocked(api.onNexusSessionExpired).mock.calls[0]![0]())
    expect(screen.getByText(t('nexusSession.expired'))).toBeTruthy()
    act(() => vi.mocked(api.onNexusSignedOut).mock.calls[0]![0]())
    expect(screen.queryByText(t('nexusSession.expired'))).toBeNull()
})

function expectActive(source: 'nexus' | 'modworkshop' | 'installed') {
    expect(screen.getByTestId(source).getAttribute('data-active')).toBe('true')
}

test('restored workspace waits for sources and preserves a valid saved Nexus selection', async () => {
    localStorage.setItem('modrex:pd3:browse-source', 'nexus')
    let resolveSources!: (sources: SourceInfo[]) => void
    mocks.sources.mockReturnValue(
        new Promise<SourceInfo[]>((resolve) => {
            resolveSources = resolve
        })
    )
    await mount()
    expect(screen.getByRole('status').textContent).toBe('Loading mod sources...')
    expect(screen.queryByTestId('nexus')).toBeNull()
    expect(mocks.path).not.toHaveBeenCalled()
    expect(mocks.installed).not.toHaveBeenCalled()
    expect(localStorage.getItem('modrex:pd3:browse-source')).toBe('nexus')

    await act(async () => resolveSources([modworkshop, nexus]))
    expectActive('nexus')
    expect(screen.queryByTestId('modworkshop')).toBeNull()
    await vi.waitFor(() => expect(mocks.startup).toHaveBeenCalledWith('ready'))
})

test('Nexus-only games choose their declared source on first use', async () => {
    mocks.sources.mockResolvedValue([nexus])
    await mount()
    await screen.findByTestId('nexus')
    expectActive('nexus')
    expect(screen.queryByTestId('modworkshop')).toBeNull()
})

test('a stale saved provider falls back to the first declared provider', async () => {
    localStorage.setItem('modrex:pd3:browse-source', 'modworkshop')
    mocks.sources.mockResolvedValue([nexus])
    await mount()
    await screen.findByTestId('nexus')
    expectActive('nexus')
    expect(screen.queryByTestId('modworkshop')).toBeNull()
})

test('the default follows registry order rather than a hardcoded provider', async () => {
    mocks.sources.mockResolvedValue([nexus, modworkshop])
    await mount()
    await screen.findByTestId('nexus')
    expectActive('nexus')
})

test('dual-provider games keep the normal default and save switches across restart', async () => {
    const first = await mount()
    await screen.findByTestId('modworkshop')
    expectActive('modworkshop')
    fireEvent.click(screen.getByRole('button', { name: 'Choose Nexus' }))
    expectActive('nexus')
    expect(localStorage.getItem('modrex:pd3:browse-source')).toBe('nexus')
    first.unmount()

    await mount()
    await screen.findByTestId('nexus')
    expectActive('nexus')
    fireEvent.click(screen.getByRole('button', { name: 'Choose ModWorkshop' }))
    expectActive('modworkshop')
    expect(localStorage.getItem('modrex:pd3:browse-source')).toBe('modworkshop')
})

test('providerless games open Installed without a blank Browse view', async () => {
    mocks.sources.mockResolvedValue([])
    await mount()
    await screen.findByTestId('installed')
    expectActive('installed')
    expect(screen.queryByTestId('nexus')).toBeNull()
    expect(screen.queryByTestId('modworkshop')).toBeNull()
    expect(
        within(screen.getByRole('complementary')).queryByRole('button', {
            name: 'Browse Mods',
        })
    ).toBeNull()
})

test('source initialization errors are visible and retry preserves the workspace choice', async () => {
    localStorage.setItem('modrex:pd3:browse-source', 'nexus')
    mocks.sources.mockRejectedValueOnce(new Error('Source registry unavailable'))
    const { unmount } = await mount()
    expect((await screen.findByRole('alert')).textContent).toContain(
        'Mod sources could not be loaded.'
    )
    expect(screen.getByRole('alert').textContent).toContain('Source registry unavailable')
    expect(mocks.path).not.toHaveBeenCalled()
    expect(mocks.startup).toHaveBeenCalledWith('error')
    expect(mocks.log).toHaveBeenCalledWith(
        'Mod source initialization failed: Error: Source registry unavailable'
    )
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
    await screen.findByTestId('nexus')
    expectActive('nexus')
    expect(mocks.sources).toHaveBeenCalledTimes(2)
    expect(localStorage.getItem('modrex:scope')).toBe('game')
    expect(localStorage.getItem('modrex:pd3:browse-source')).toBe('nexus')
    unmount()
})

test('picker and global settings remain accessible while sources are loading', async () => {
    mocks.sources.mockReturnValue(new Promise<SourceInfo[]>(() => {}))
    await mount()
    fireEvent.click(screen.getByRole('button', { name: 'Change game' }))
    expect(screen.getByRole('heading', { name: 'Games' })).toBeTruthy()
    fireEvent.click(screen.getByRole('button', { name: 'Settings' }))
    expect(screen.getByRole('heading', { name: 'Global settings' })).toBeTruthy()
    expect(mocks.path).not.toHaveBeenCalled()
    expect(mocks.installed).not.toHaveBeenCalled()
})

test('the update notice shows on the picker without the other banners', async () => {
    localStorage.setItem('modrex:scope', 'picker')
    const { default: App } = await import('./App')
    const { api } = await import('./api')
    const { t } = await import('./i18n')
    const version = '0.18.0-nightly.20261108.2'
    render(<App updated={{ version, releaseUrl: 'https://example.invalid/nightly' }} />)
    expect(await screen.findByText(t('app.updatedNotice', { version }))).toBeTruthy()
    act(() => vi.mocked(api.onNexusSessionExpired).mock.calls[0]![0]())
    expect(screen.queryByText(t('nexusSession.expired'))).toBeNull()
})

test('asks a user who opted in under an earlier policy to review it', async () => {
    mocks.consent.mockResolvedValue('outdated')
    await mount()
    const policyProps = () => mocks.policyDialog.mock.lastCall![0] as DialogProps
    await vi.waitFor(() => expect(policyProps().open).toBe(true))
    expect(mocks.consentDialog.mock.lastCall![0]).toMatchObject({ open: false })

    act(() => policyProps().onChoice(true))
    expect(mocks.setConsent).toHaveBeenCalledWith(true)
    expect(policyProps().open).toBe(false)
    expect(mocks.language).toHaveBeenCalledWith('en', navigator.language)
})

test('declining the changed policy turns analytics off', async () => {
    mocks.consent.mockResolvedValue('outdated')
    await mount()
    const policyProps = () => mocks.policyDialog.mock.lastCall![0] as DialogProps
    await vi.waitFor(() => expect(policyProps().open).toBe(true))

    act(() => policyProps().onChoice(false))
    expect(mocks.setConsent).toHaveBeenCalledWith(false)
    expect(policyProps().open).toBe(false)
})

test('an answer that could not be saved still lets the user in', async () => {
    mocks.consent.mockResolvedValue('outdated')
    mocks.setConsent.mockRejectedValue(new Error('disk full'))
    await mount()
    const policyProps = () => mocks.policyDialog.mock.lastCall![0] as DialogProps
    await vi.waitFor(() => expect(policyProps().open).toBe(true))

    act(() => policyProps().onChoice(true))
    await vi.waitFor(() => expect(mocks.consent).toHaveBeenCalledTimes(2))
    await act(async () => {})

    expect(policyProps().open).toBe(false)
    expect(mocks.log).toHaveBeenCalledWith(expect.stringContaining('disk full'))
})

test('a mod link opens its game and page from the game picker', async () => {
    localStorage.setItem('modrex:scope', 'picker')
    await mount()
    await screen.findByRole('heading', { name: 'Games' })
    const { api } = await import('./api')
    act(() =>
        vi.mocked(api.onOpenModLink).mock.calls[0]![0]({
            kind: 'open',
            request: { gameId: 'pd3', source: 'nexus', modId: 42, detail: null },
        })
    )
    expect(await screen.findByRole('heading', { name: 'Detail nexus 42' })).toBeTruthy()
    expect(localStorage.getItem('modrex:active-game')).toBe('pd3')
})

test('a mod link for a game this build does not know is logged and ignored', async () => {
    await mount()
    await screen.findByTestId('modworkshop')
    const { api } = await import('./api')
    act(() =>
        vi.mocked(api.onOpenModLink).mock.calls[0]![0]({
            kind: 'open',
            request: { gameId: 'unknown', source: 'nexus', modId: 42, detail: null },
        })
    )
    expect(mocks.log).toHaveBeenCalledWith('Mod link for an unknown game: unknown')
    expect(screen.queryByRole('heading', { name: /Detail/ })).toBeNull()
    expect(screen.getByRole('alert').textContent).toBe(
        "This mod is for a game Modrex doesn't support yet."
    )
})

test('a failed newer link cancels a page still waiting for its workspace', async () => {
    localStorage.setItem('modrex:scope', 'picker')
    await mount()
    await screen.findByRole('heading', { name: 'Games' })
    const { api } = await import('./api')
    const deliver = vi.mocked(api.onOpenModLink).mock.calls[0]![0]
    act(() => {
        deliver({
            kind: 'open',
            request: { gameId: 'pd3', source: 'nexus', modId: 42, detail: null },
        })
        deliver({ kind: 'failed', reason: 'notFound', page: null })
    })
    expect(await screen.findByRole('alert')).toBeTruthy()
    expect(screen.queryByRole('heading', { name: /Detail/ })).toBeNull()
})

test('a mod link that cannot open says why and offers the mod page', async () => {
    await mount()
    await screen.findByTestId('modworkshop')
    const { api } = await import('./api')
    act(() =>
        vi.mocked(api.onOpenModLink).mock.calls[0]![0]({
            kind: 'failed',
            reason: 'notFound',
            page: 'https://modworkshop.net/mod/7',
        })
    )
    expect(screen.getByRole('alert').textContent).toBe(
        'This mod could not be found. It may have been removed or hidden.'
    )
    fireEvent.click(screen.getByRole('button', { name: 'Open mod page' }))
    expect(api.openExternal).toHaveBeenCalledWith('https://modworkshop.net/mod/7')
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }))
    expect(screen.queryByRole('alert')).toBeNull()
})

// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import type { GameId } from '../../../shared/types'

vi.mock('../api')
vi.mock('./SourceSelect', () => ({ SourceSelect: () => null }))
vi.mock('./ScrollArea', () => ({
    ScrollArea: ({ children }: { children: ReactNode }) => <div>{children}</div>,
}))
vi.mock('./ModCard', () => ({ ModCard: () => null }))

import { setIncludeAdultMods } from '../nexusAdultContent'
import { api } from '../api'
import { loadSourceRegistry } from '../sources'
import { t } from '../i18n'
import { NexusBrowsePage } from './NexusBrowsePage'
import { TooltipProvider } from './Tooltip'
import { resetNexusSignInForTests } from '../hooks/useNexusSignIn'

beforeEach(async () => {
    localStorage.clear()
    vi.mocked(api.isNexusSignedIn).mockResolvedValue(false)
    vi.mocked(api.nexusOAuthStart).mockResolvedValue(undefined)
    vi.mocked(api.onNexusOAuthCallbackReceived).mockImplementation(() => vi.fn())
    vi.mocked(api.onNexusOAuthFailed).mockImplementation(() => vi.fn())
    vi.mocked(api.onNexusOAuthSignedIn).mockImplementation(() => vi.fn())
    vi.mocked(api.onNexusSessionExpired).mockImplementation(() => vi.fn())
    vi.mocked(api.onNexusSignedOut).mockImplementation(() => vi.fn())
    vi.mocked(api.nexusListTags).mockResolvedValue([])
    vi.mocked(api.listSources).mockResolvedValue([
        {
            id: 'nexus',
            games: [
                { gameId: 'ron', nativeId: 'readyornot' },
                { gameId: 'pd3', nativeId: 'payday3' },
            ],
        },
    ])
    await loadSourceRegistry()
})

afterEach(() => {
    cleanup()
    resetNexusSignInForTests()
    vi.useRealTimers()
    vi.resetAllMocks()
})

async function renderPage(activeGame: GameId = 'ron') {
    render(
        <TooltipProvider>
            <NexusBrowsePage
                activeGame={activeGame}
                isActive
                source="nexus"
                onSourceChange={vi.fn()}
                gamePath={null}
                installed={[]}
                onRefreshInstalled={vi.fn()}
                onOpenDetail={vi.fn()}
            />
        </TooltipProvider>
    )
    const button = await screen.findByRole('button', { name: t('settings.nexusAccount.signIn') })
    // The prompt mounts after the async signed-in check, and the shared sign-in store
    // subscribes in an effect that can commit after the button is already in the DOM.
    await waitFor(() => expect(api.onNexusOAuthFailed).toHaveBeenCalled())
    return button
}

describe('Nexus browse sign-in', () => {
    it('hides the loaded pagination footer on sign-out and clears expiry guidance', async () => {
        await renderPage()
        vi.mocked(api.nexusSearchMods).mockResolvedValue({
            data: [],
            meta: { total: 5151, current_page: 1, last_page: 215, per_page: 24 },
        })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        await screen.findByText(t('nexus.modCount', { total: 5151 }))
        expect(screen.getByRole('button', { name: '215' })).toBeTruthy()
        act(() => vi.mocked(api.onNexusSignedOut).mock.calls[0]![0]())
        expect(screen.queryByText(t('nexus.modCount', { total: 5151 }))).toBeNull()
        expect(screen.queryByRole('button', { name: '215' })).toBeNull()
        expect(screen.getByRole('button', { name: t('settings.nexusAccount.signIn') })).toBeTruthy()
        act(() => vi.mocked(api.onNexusSessionExpired).mock.calls[0]![0]())
        expect(screen.getByText(t('nexus.sessionExpiredHint'))).toBeTruthy()
        act(() => vi.mocked(api.onNexusSignedOut).mock.calls[0]![0]())
        expect(screen.queryByText(t('nexus.sessionExpiredHint'))).toBeNull()
    })

    it('keeps the pagination footer mounted while the next page loads', async () => {
        await renderPage()
        const meta = { total: 5151, current_page: 1, last_page: 215, per_page: 24 }
        vi.mocked(api.nexusSearchMods).mockResolvedValueOnce({ data: [], meta })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        const pageTwo = await screen.findByRole('button', { name: '2' })
        let resolveNext!: () => void
        vi.mocked(api.nexusSearchMods).mockReturnValueOnce(
            new Promise((resolve) => {
                resolveNext = () => resolve({ data: [], meta: { ...meta, current_page: 2 } })
            })
        )
        fireEvent.click(pageTwo)
        await waitFor(() => expect(api.nexusSearchMods).toHaveBeenCalledTimes(2))
        expect(screen.getByRole('button', { name: '215' })).toBeTruthy()
        expect(screen.getByText(t('nexus.modCount', { total: 5151 }))).toBeTruthy()
        await act(async () => resolveNext())
        expect(screen.getByRole('button', { name: '215' })).toBeTruthy()
    })

    it.each(['ron', 'pd3'] as const)(
        'offers direct sign-in for %s and disables filters',
        async (game) => {
            await renderPage(game)
            expect(screen.queryByText(t('nexus.goToSettings'))).toBeNull()
            expect(screen.queryByText(t('nexus.signInRequired'))).toBeNull()
            expect(screen.getByRole<HTMLInputElement>('textbox').disabled).toBe(true)
            expect(screen.getByRole<HTMLButtonElement>('combobox').disabled).toBe(true)
        }
    )

    it('starts sign-in from the prompt and shows its progress', async () => {
        const button = await renderPage()
        fireEvent.click(button)
        expect(api.nexusOAuthStart).toHaveBeenCalledOnce()
        expect(screen.getByText(t('settings.nexusAccount.awaitingBrowser'))).toBeTruthy()
    })

    it('loads mods in place once sign-in succeeds', async () => {
        const button = await renderPage()
        fireEvent.click(button)
        vi.mocked(api.nexusSearchMods).mockResolvedValue({
            data: [],
            meta: { total: 0, current_page: 1, last_page: 1, per_page: 24 },
        })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        await waitFor(() =>
            expect(screen.getByRole<HTMLInputElement>('textbox').disabled).toBe(false)
        )
        expect(screen.queryByRole('button', { name: t('settings.nexusAccount.signIn') })).toBeNull()
    })

    it('offers sign-in again when the session expires', async () => {
        await renderPage()
        act(() => vi.mocked(api.onNexusSessionExpired).mock.calls[0]![0]())
        expect(screen.getByText(t('nexus.sessionExpiredHint'))).toBeTruthy()
        expect(screen.getByRole('button', { name: t('nexusSession.signIn') })).toBeTruthy()
    })
})

it('replaces opted-in results when the adult setting is switched off', async () => {
    await renderPage()
    vi.mocked(api.isNexusSignedIn).mockResolvedValue(true)
    vi.mocked(api.nexusSearchMods).mockImplementation(
        async (_game, _query, _sort, _offset, includeAdult) => ({
            data: [],
            meta: { total: includeAdult ? 40 : 35, current_page: 1, last_page: 2, per_page: 24 },
        })
    )
    act(() => vi.mocked(api.onNexusOAuthSignedIn).mock.calls[0]![0]())
    await screen.findByText(t('nexus.modCount', { total: 35 }))
    act(() => setIncludeAdultMods(true))
    await screen.findByText(t('nexus.modCount', { total: 40 }))
    act(() => setIncludeAdultMods(false))
    expect(screen.queryByText(t('nexus.modCount', { total: 40 }))).toBeNull()
    await screen.findByText(t('nexus.modCount', { total: 35 }))
})

describe('Nexus browse tags', () => {
    it('filters by tag name, requiring included tags and ruling out excluded ones', async () => {
        await renderPage()
        vi.mocked(api.nexusListTags).mockResolvedValue([
            { id: 4902, name: 'AI Assisted', color: '' },
            { id: 1075, name: "Modder's Resource", color: '' },
        ])
        vi.mocked(api.nexusSearchMods).mockResolvedValue({
            data: [],
            meta: { total: 0, current_page: 1, last_page: 1, per_page: 24 },
        })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        fireEvent.click(await screen.findByRole('button', { name: t('browse.tags') }))
        expect(api.nexusListTags).toHaveBeenCalledWith('ron', false)
        fireEvent.click(screen.getByRole('button', { name: "Modder's Resource" }))
        fireEvent.click(screen.getByRole('button', { name: 'AI Assisted' }))
        fireEvent.click(screen.getByRole('button', { name: 'AI Assisted' }))
        await waitFor(() =>
            expect(api.nexusSearchMods).toHaveBeenLastCalledWith(
                'ron',
                '',
                expect.any(String),
                0,
                false,
                ["Modder's Resource"],
                ['AI Assisted']
            )
        )
    })

    it('ignores results for earlier filters that answer while new ones wait', async () => {
        await renderPage()
        // Two pages, because the footer shows the count only when there is a second.
        const meta = { total: 0, current_page: 1, last_page: 2, per_page: 24 }
        let answerFirst!: () => void
        vi.mocked(api.nexusSearchMods).mockReturnValueOnce(
            new Promise((resolve) => {
                answerFirst = () => resolve({ data: [], meta: { ...meta, total: 999 } })
            })
        )
        vi.mocked(api.nexusSearchMods).mockResolvedValue({ data: [], meta: { ...meta, total: 5 } })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        await waitFor(() => expect(api.nexusSearchMods).toHaveBeenCalledTimes(1))
        fireEvent.change(screen.getByRole('textbox'), { target: { value: 'hud' } })
        await act(async () => answerFirst())
        expect(screen.queryByText(t('nexus.modCount', { total: 999 }))).toBeNull()
        expect(await screen.findByText(t('nexus.modCount', { total: 5 }))).toBeTruthy()
    })

    it('asks for an empty tag list only once', async () => {
        vi.mocked(api.isNexusSignedIn).mockResolvedValue(true)
        vi.mocked(api.nexusSearchMods).mockResolvedValue({
            data: [],
            meta: { total: 0, current_page: 1, last_page: 1, per_page: 24 },
        })
        const page = (isActive: boolean) => (
            <TooltipProvider>
                <NexusBrowsePage
                    activeGame="ron"
                    isActive={isActive}
                    source="nexus"
                    onSourceChange={vi.fn()}
                    gamePath={null}
                    installed={[]}
                    onRefreshInstalled={vi.fn()}
                    onOpenDetail={vi.fn()}
                />
            </TooltipProvider>
        )
        const { rerender } = render(page(true))
        await waitFor(() => expect(api.nexusListTags).toHaveBeenCalledTimes(1))
        await act(async () => rerender(page(false)))
        await act(async () => rerender(page(true)))
        await waitFor(() => expect(api.isNexusSignedIn).toHaveBeenCalledTimes(2))
        expect(api.nexusListTags).toHaveBeenCalledTimes(1)
    })

    it('reports a tag list that fails to load', async () => {
        await renderPage()
        vi.mocked(api.nexusListTags).mockRejectedValue('Nexus is unavailable')
        vi.mocked(api.nexusSearchMods).mockResolvedValue({
            data: [],
            meta: { total: 0, current_page: 1, last_page: 1, per_page: 24 },
        })
        act(() => {
            for (const [onSignedIn] of vi.mocked(api.onNexusOAuthSignedIn).mock.calls) onSignedIn()
        })
        expect(await screen.findByText(/Nexus is unavailable/)).toBeTruthy()
        expect(screen.queryByRole('button', { name: t('browse.tags') })).toBeNull()
    })
})

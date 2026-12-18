// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'

vi.mock('../api')
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))
vi.mock('./StorageSettings', () => ({ StorageSettings: () => null }))
vi.mock('./SisrSettings', () => ({ SisrSettings: () => null }))
// The summary asks Nexus about the account, so it stands in with the line it always shows.
vi.mock('./NexusAccountSummary', async () => {
    const { t } = await import('../i18n')
    return { NexusAccountSummary: () => <span>{t('settings.nexusAccount.signedIn')}</span> }
})
vi.mock('./TranslationStatusDialog', () => ({ TranslationStatusDialog: () => null }))
vi.mock('../appVersion', () => ({ isNightlyBuild: false }))

import { api } from '../api'
import { t } from '../i18n'
import { SettingsPage } from './SettingsPage'
import { TooltipProvider } from './Tooltip'

type Callback = () => void
const listeners: Record<'signedIn' | 'signedOut' | 'expired', Callback[]> = {
    signedIn: [],
    signedOut: [],
    expired: [],
}

function emit(event: keyof typeof listeners) {
    act(() => listeners[event].forEach((callback) => callback()))
}

beforeEach(() => {
    localStorage.setItem('modrex:settings-tab:global', 'advanced')
    vi.mocked(api.isNexusSignedIn).mockResolvedValue(true)
    vi.mocked(api.secretStoreAvailable).mockResolvedValue(true)
    vi.mocked(api.onNexusOAuthSignedIn).mockImplementation((callback) => {
        listeners.signedIn.push(callback)
        return vi.fn()
    })
    vi.mocked(api.onNexusSignedOut).mockImplementation((callback) => {
        listeners.signedOut.push(callback)
        return vi.fn()
    })
    vi.mocked(api.onNexusSessionExpired).mockImplementation((callback) => {
        listeners.expired.push(callback)
        return vi.fn()
    })
    vi.mocked(api.onNexusOAuthCallbackReceived).mockImplementation(() => vi.fn())
    vi.mocked(api.onNexusOAuthFailed).mockImplementation(() => vi.fn())
})

afterEach(() => {
    cleanup()
    localStorage.clear()
    for (const list of Object.values(listeners)) list.length = 0
    vi.resetAllMocks()
})

function settingsPage(appUpdatesSupported = false, updateChannel?: 'stable') {
    return (
        <TooltipProvider>
            <SettingsPage
                isActive
                analyticsConsent={false}
                onAnalyticsConsent={vi.fn()}
                discordPresenceEnabled={false}
                onDiscordPresenceEnabled={vi.fn()}
                appUpdatesSupported={appUpdatesSupported}
                updateChannel={updateChannel}
                onUpdateChannel={vi.fn()}
            />
        </TooltipProvider>
    )
}

async function renderSettings() {
    render(settingsPage())
    await screen.findByText(t('settings.nexusAccount.signedIn'))
}

async function signOut() {
    fireEvent.click(screen.getByRole('button', { name: t('settings.nexusAccount.signOut') }))
    const dialog = await screen.findByRole('dialog')
    await act(async () => {
        fireEvent.click(
            within(dialog).getByRole('button', { name: t('settings.nexusAccount.signOutConfirm') })
        )
    })
}

describe('Nexus account settings', () => {
    it('keeps a sign-in that lands while sign-out is still revoking', async () => {
        let finish: () => void = () => {}
        vi.mocked(api.nexusSignOut).mockReturnValue(
            new Promise<void>((resolve) => (finish = resolve))
        )
        await renderSettings()
        await signOut()
        emit('signedOut')
        expect(screen.getByText(t('settings.nexusAccount.signIn'))).toBeTruthy()
        emit('signedIn')
        await act(async () => finish())
        expect(screen.getByText(t('settings.nexusAccount.signedIn'))).toBeTruthy()
    })

    it('clears a failed sign-out once the session changes', async () => {
        vi.mocked(api.nexusSignOut).mockRejectedValue('could not write settings.json')
        await renderSettings()
        await signOut()
        const failure = t('settings.nexusAccount.signOutFailed', {
            error: 'could not write settings.json',
        })
        expect(screen.getByText(failure)).toBeTruthy()
        expect(screen.getByText(t('settings.nexusAccount.signedIn'))).toBeTruthy()
        emit('expired')
        expect(screen.queryByText(failure)).toBeNull()
    })
})

it('reveals update controls and the following sections together once the channel is known', async () => {
    localStorage.setItem('modrex:settings-tab:global', 'application')
    const view = render(settingsPage(true))
    const language = screen.getByText(t('settings.language.title'))
    expect(screen.queryByText(t('settings.updates.check'))).toBeNull()
    expect(screen.queryByText(t('telemetry.settingsTitle'))).toBeNull()
    view.rerender(settingsPage(true, 'stable'))
    expect(screen.getByText(t('settings.language.title'))).toBe(language)
    expect(screen.getByText(t('settings.updates.check'))).toBeTruthy()
    expect(screen.getByText(t('telemetry.settingsTitle'))).toBeTruthy()
})

it('shows a failed account lookup instead of leaving a placeholder or offering sign-in', async () => {
    vi.mocked(api.isNexusSignedIn).mockRejectedValue(new Error('unavailable'))
    render(settingsPage())
    expect(screen.queryByText(t('settings.nexusAccount.signIn'))).toBeNull()
    expect((await screen.findByRole('alert')).textContent).toContain('unavailable')
    emit('signedIn')
    expect(screen.getByText(t('settings.nexusAccount.signedIn'))).toBeTruthy()
})

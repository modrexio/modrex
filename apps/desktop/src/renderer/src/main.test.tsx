// @vitest-environment happy-dom
import { act, cleanup, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, test, vi } from 'vitest'
import type { UpdatedNotice } from './api'

const mocks = vi.hoisted(() => ({
    nightly: false,
    gate: vi.fn(),
    renderLocale: vi.fn(),
    logError: vi.fn(),
}))

vi.mock('@tauri-apps/plugin-log', () => ({ error: mocks.logError }))
vi.mock('./appVersion', () => ({
    get isNightlyBuild() {
        return mocks.nightly
    },
}))
vi.mock('./api', () => ({ api: { waitForStartupGate: mocks.gate } }))
beforeEach(() => {
    vi.resetModules()
    mocks.gate.mockReset()
    mocks.renderLocale.mockClear()
    localStorage.clear()
    vi.doMock('./App', async () => {
        const { t } = await import('./i18n')
        return {
            default: ({ updated }: { updated: UpdatedNotice | null }) => {
                mocks.renderLocale(t('common.install'))
                return <p>{updated ? 'app updated to ' + updated.version : 'app'}</p>
            },
        }
    })
    document.body.innerHTML = '<div id="root"></div>'
})

afterEach(() => {
    cleanup()
    vi.doUnmock('./i18n/de.json')
    vi.restoreAllMocks()
})

async function load() {
    await act(async () => {
        await import('./main')
    })
}

test('a stable build renders at once and never asks for the gate', async () => {
    mocks.nightly = false
    await load()
    expect(screen.getByText('app')).toBeTruthy()
    expect(mocks.gate).not.toHaveBeenCalled()
})

test('the first app render uses the saved language', async () => {
    mocks.nightly = false
    localStorage.setItem('modrex:locale', 'de')
    await load()
    await act(() => vi.dynamicImportSettled())
    expect(mocks.renderLocale).toHaveBeenCalledExactlyOnceWith('Installieren')
})

test('the nightly gate opens while a saved locale loads and the first render waits for both', async () => {
    mocks.nightly = true
    const notice = { version: '0.17.0-nightly.20261108.1', releaseUrl: 'url' }
    mocks.gate.mockResolvedValue(notice)
    localStorage.setItem('modrex:locale', 'de')
    let finishLocale!: () => void
    const pending = new Promise<void>((resolve) => (finishLocale = resolve))
    vi.doMock('./i18n/de.json', async (importOriginal: <M>() => Promise<M>) => {
        await pending
        return importOriginal()
    })

    await load()
    expect(mocks.gate).toHaveBeenCalledTimes(1)
    expect(mocks.renderLocale).not.toHaveBeenCalled()
    await act(async () => {
        finishLocale()
        await vi.dynamicImportSettled()
    })
    expect(mocks.renderLocale).toHaveBeenCalledExactlyOnceWith('Installieren')
    expect(screen.getByText('app updated to ' + notice.version)).toBeTruthy()
})

test('a failed saved locale load is reported and the first render uses English', async () => {
    mocks.nightly = false
    localStorage.setItem('modrex:locale', 'de')
    mocks.logError.mockClear()
    vi.doMock('./i18n/de.json', () => {
        throw new Error('Locale chunk unavailable')
    })

    await load()
    await act(() => vi.dynamicImportSettled())
    expect(mocks.renderLocale).toHaveBeenCalledExactlyOnceWith('Install')
    expect(mocks.logError).toHaveBeenCalledExactlyOnceWith(
        expect.stringMatching(/^Failed to load locale de: Error/)
    )
    expect(localStorage.getItem('modrex:locale')).toBe('de')
})

test('a nightly build renders only once the gate opens, with its notice', async () => {
    mocks.nightly = true
    let open!: (notice: UpdatedNotice | null) => void
    mocks.gate.mockReturnValue(new Promise((resolve) => (open = resolve)))
    await load()
    expect(screen.queryByText(/app/)).toBeNull()
    await act(async () => open({ version: '0.17.0-nightly.20261108.1', releaseUrl: 'url' }))
    expect(screen.getByText('app updated to 0.17.0-nightly.20261108.1')).toBeTruthy()
})

test('a nightly build still renders when the gate request fails', async () => {
    mocks.nightly = true
    mocks.gate.mockRejectedValue(new Error('ipc down'))
    await load()
    expect(screen.getByText('app')).toBeTruthy()
})

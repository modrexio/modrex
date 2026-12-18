// @vitest-environment happy-dom
import { afterEach, expect, test, vi } from 'vitest'
import { act, cleanup, render, screen } from '@testing-library/react'
import { api, type DetectedInstall } from '../api'
import { detectSettingsInstalls } from '../settingsCache'
import { GameSettings } from './GameSettings'

vi.mock('../api')
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))

afterEach(() => {
    cleanup()
    vi.resetAllMocks()
})

test('uses the saved Xbox layout while sharing the workspace drive scan', async () => {
    let finish!: (found: DetectedInstall[]) => void
    vi.mocked(api.getDetectedInstalls).mockReturnValue(new Promise((resolve) => (finish = resolve)))
    vi.mocked(api.getGameSettings).mockResolvedValue({ launcher: 'xbox' })
    const scan = detectSettingsInstalls('pd3')
    render(
        <GameSettings
            activeGame="pd3"
            gamePath={null}
            gamePathReady={false}
            onGamePathChange={vi.fn()}
        />
    )
    const browse = screen.getByRole('button', { name: 'Browse' })
    const options = await screen.findByRole('textbox', { name: 'Launch Options' })
    expect(options.hasAttribute('disabled')).toBe(true)
    expect(screen.getByText('Crash reporter cleanup')).toBeTruthy()
    expect(api.getDetectedInstalls).toHaveBeenCalledTimes(1)
    await act(async () => {
        finish([{ launcher: 'steam', gamePath: '/steam' }])
        await scan
    })
    expect(screen.getByRole('combobox').textContent).toContain('Xbox')
    expect(screen.getByRole('button', { name: 'Browse' })).toBe(browse)
    expect(screen.getByRole('textbox')).toBe(options)
})

test('keeps scans separate across games and releases a failed scan for retry', async () => {
    const scan = vi.mocked(api.getDetectedInstalls)
    scan.mockRejectedValueOnce(new Error('drive missing')).mockResolvedValue([])
    const pd2 = detectSettingsInstalls('pd2')
    const cb = detectSettingsInstalls('cb')
    await expect(pd2).rejects.toThrow('drive missing')
    await expect(cb).resolves.toEqual([])
    await expect(detectSettingsInstalls('pd2')).resolves.toEqual([])
    expect(scan.mock.calls).toEqual([['pd2'], ['cb'], ['pd2']])
})

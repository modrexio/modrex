// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'

const mocks = vi.hoisted(() => ({ reset: vi.fn() }))

vi.mock('../api', () => ({
    api: {
        getStorageUsage: vi.fn().mockResolvedValue({ thumbnails: 0, indexDb: 0, news: 0 }),
        resetAppSettings: mocks.reset,
    },
}))

import { StorageSettings } from './StorageSettings'

afterEach(() => {
    cleanup()
    localStorage.clear()
})

test('a reset that failed says so and keeps the saved preferences', async () => {
    mocks.reset.mockRejectedValue('Could not save your settings: disk full')
    localStorage.setItem('modrex:scope', 'pd2')
    render(<StorageSettings />)
    fireEvent.click(await screen.findByRole('button', { name: 'Reset settings' }))
    const dialog = screen.getByRole('dialog')
    await act(async () => {
        fireEvent.click(within(dialog).getAllByRole('button').at(-1)!)
    })

    expect(mocks.reset).toHaveBeenCalledTimes(1)
    expect(screen.getByRole('alert').textContent).toBe('Could not save your settings: disk full')
    expect(localStorage.getItem('modrex:scope')).toBe('pd2')
})

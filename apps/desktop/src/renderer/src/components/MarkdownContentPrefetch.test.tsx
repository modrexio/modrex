// @vitest-environment happy-dom
import { afterEach, describe, expect, it, vi } from 'vitest'
import { cleanup, renderHook } from '@testing-library/react'

const rendererLoaded = vi.fn()

async function loadMarkdownContent() {
    vi.resetModules()
    vi.doMock('./MarkdownContentImpl', () => {
        rendererLoaded()
        return { MarkdownContent: () => null, ModworkshopMarkup: () => null }
    })
    return import('./MarkdownContent')
}

afterEach(() => {
    cleanup()
    vi.useRealTimers()
    rendererLoaded.mockClear()
})

describe('usePrefetchMarkdownRenderer', () => {
    it('schedules nothing when the module loads', async () => {
        vi.useFakeTimers()
        await loadMarkdownContent()
        expect(vi.getTimerCount()).toBe(0)
    })

    it('loads the renderer two seconds after mounting', async () => {
        vi.useFakeTimers()
        const { usePrefetchMarkdownRenderer } = await loadMarkdownContent()
        renderHook(() => usePrefetchMarkdownRenderer())
        await vi.advanceTimersByTimeAsync(2000)
        await vi.waitFor(() => expect(rendererLoaded).toHaveBeenCalledTimes(1))
    })

    it('never loads the renderer once unmounted', async () => {
        vi.useFakeTimers()
        const { usePrefetchMarkdownRenderer } = await loadMarkdownContent()
        const { unmount } = renderHook(() => usePrefetchMarkdownRenderer())
        unmount()
        await vi.advanceTimersByTimeAsync(5000)
        expect(vi.getTimerCount()).toBe(0)
        expect(rendererLoaded).not.toHaveBeenCalled()
    })
})

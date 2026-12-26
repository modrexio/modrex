// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { useDragDrop } from './useDragDrop'

afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
})

function List() {
    const { scrollContainerRef, onModPointerDown } = useDragDrop({
        tabMods: [],
        folders: [],
        gamePath: 'C:/game',
        modData: new Map(),
        onRefreshInstalled: async () => {},
        activeGame: 'pd3',
    })
    return (
        <div ref={scrollContainerRef} data-testid="list">
            <span data-testid="handle" onPointerDown={(event) => onModPointerDown(event, 'mod')} />
        </div>
    )
}

test('drag scrolling follows time and does not jump after a freeze', async () => {
    let frame: FrameRequestCallback = () => {}
    vi.spyOn(window, 'requestAnimationFrame').mockImplementation((callback) => {
        frame = callback
        return 1
    })
    vi.spyOn(performance, 'now').mockReturnValue(1000)
    vi.spyOn(document, 'elementFromPoint').mockReturnValue(null)
    render(<List />)
    const list = screen.getByTestId('list')
    vi.spyOn(list, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 400, 600))
    const scrollBy = vi.spyOn(list, 'scrollBy').mockImplementation(() => {})

    await act(async () => {
        fireEvent.pointerDown(screen.getByTestId('handle'), {
            button: 0,
            pointerId: 1,
            clientX: 10,
            clientY: 300,
        })
        fireEvent.pointerMove(window, { pointerId: 1, clientX: 10, clientY: 600 })
    })
    for (const time of [1025, 1050, 2050, 2075]) frame(time)

    expect(scrollBy.mock.calls).toEqual([
        [0, 18],
        [0, 18],
        [0, 36],
        [0, 18],
    ])
    fireEvent.pointerCancel(window)
})

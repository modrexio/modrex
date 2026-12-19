// @vitest-environment happy-dom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import { afterEach, expect, test, vi } from 'vitest'
import { GAMES } from '@modrex/games'
import type { InstalledMod_Serialize } from '../../shared/bindings'

function deferred<T>() {
    let resolve!: (value: T) => void
    const promise = new Promise<T>((done) => {
        resolve = done
    })
    return { promise, resolve }
}

function localMod(uid: string, id: number, name: string, priority: number): InstalledMod_Serialize {
    return {
        uid,
        id,
        installId: uid,
        filename: `${uid}.pak`,
        name,
        priority,
        installedAt: '',
        version: '1',
        source: 'local',
        enabled: true,
        nexusMissedAt: new Date().toISOString(),
    }
}

async function mountInstalled({ workshop = false, collapsed = false } = {}) {
    window.history.replaceState({}, '', '/?library=empty')
    localStorage.setItem('modrex:active-game', 'pd3')
    localStorage.setItem('modrex:active-view', 'installed')
    localStorage.setItem('modrex:pd3:installed-view', 'list')

    const [{ commands }, { library }, { api }] = await Promise.all([
        import('./commands'),
        import('./library'),
        import('../src/api'),
    ])
    const lib = library('pd3')
    const parent = lib.createFolder('Collections', null)
    const child = lib.createFolder('Interface', parent.id)
    if (collapsed) {
        localStorage.setItem('modrex:pd3:collapsed-folders', JSON.stringify([parent.id]))
    }
    const identity = {
        namespace: 'fixture',
        key: 'hud',
        confidence: 'exact',
        evidence: 'installProvenance',
    } as const
    lib.mods = [
        localMod('root-low', -1, 'Root low', 1),
        { ...localMod('hud-extra', -3, 'Custom HUD', 2), folderId: child.id, identity },
        localMod('root-high', -2, 'Root high', 2),
        { ...localMod('hud-main', -3, 'Custom HUD', 3), folderId: child.id, identity },
    ]

    const metadata = deferred<void>()
    const remotes = workshop
        ? (await commands.listMods(GAMES.pd3.workshopId!, null)).data.slice(0, 2)
        : []
    if (workshop) {
        const listMods = api.listMods.bind(api)
        vi.spyOn(api, 'listMods').mockImplementation(async (game, params) => {
            if (params?.ids?.length) await metadata.promise
            return listMods(game, params)
        })
        vi.spyOn(api, 'getModVersions').mockImplementation(async (ids) =>
            ids.map((id) => ({ id, status: 'missing' }))
        )
        lib.mods.push(
            ...remotes.map(({ id }, index) => ({
                ...localMod(`workshop-${id}`, id, `Local Workshop ${index}`, index + 3),
                source: 'modworkshop',
                remoteId: String(id),
                folderId: index === 0 ? child.id : null,
            }))
        )
    }

    const { default: App } = await import('../src/App')
    const { container } = render(<App />)
    await screen.findByText('Root high')
    return { api, container, metadata, child, remotes }
}

function rowIds() {
    return [...document.querySelectorAll<HTMLElement>('[data-drop-mod]')].map(
        (row) => row.dataset.dropMod
    )
}

function row(uid: string) {
    const element = document.querySelector<HTMLElement>(`[data-drop-mod="${uid}"]`)
    if (!element) throw new Error(`Missing installed row ${uid}`)
    return element
}

function toggle(uid: string) {
    return within(row(uid)).getByRole<HTMLButtonElement>('switch')
}

function startDrag(origin: HTMLElement) {
    const hit = vi.spyOn(document, 'elementFromPoint').mockReturnValue(null)
    fireEvent.pointerDown(origin, { button: 0, pointerId: 1, clientX: 10, clientY: 10 })
    fireEvent.pointerMove(window, { pointerId: 1, clientX: 30, clientY: 30 })
    expect(document.body.style.cursor).toBe('grabbing')
    return (target: HTMLElement) => {
        hit.mockReturnValue(target)
        vi.spyOn(target, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 400, 40))
        fireEvent.pointerMove(window, { pointerId: 1, clientX: 50, clientY: 30 })
    }
}

afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
    vi.doUnmock('../src/components/InstalledModItem')
    vi.resetModules()
    localStorage.clear()
    window.history.replaceState({}, '', '/')
})

test('groups files by installed record and orders rows before nested folders', async () => {
    const { child } = await mountInstalled()
    expect(rowIds()).toEqual(['root-high', 'root-low', 'hud-main'])
    expect(screen.getAllByText('Custom HUD')).toHaveLength(1)
    const header = document.querySelector(`[data-drop-folder-header="${child.id}"]`)
    expect(header?.parentElement?.contains(row('hud-main'))).toBe(true)
})

test('keeps a pending toggle on its row until the preview scan returns', async () => {
    const { api } = await mountInstalled()
    const pending = deferred<void>()
    const disable = api.disableMod.bind(api)
    const disableCall = vi.spyOn(api, 'disableMod').mockImplementation(async (...args) => {
        await pending.promise
        await disable(...args)
    })

    fireEvent.click(toggle('root-high'))
    expect(toggle('root-high').disabled).toBe(true)
    expect(toggle('root-high').getAttribute('aria-checked')).toBe('true')
    expect(toggle('root-low').disabled).toBe(false)
    expect(disableCall.mock.calls.map(([uid]) => uid)).toEqual(['root-high'])

    await act(async () => pending.resolve(undefined))
    await waitFor(() => expect(toggle('root-high').getAttribute('aria-checked')).toBe('false'))
    expect(toggle('root-high').disabled).toBe(false)
})

test('replaces the pending Workshop skeletons with the returned metadata', async () => {
    const { container, metadata, remotes } = await mountInstalled({ workshop: true })
    expect(container.querySelectorAll('[aria-hidden="true"].animate-pulse')).toHaveLength(2)
    expect(rowIds()).toEqual(['root-high', 'root-low', 'hud-main'])

    await act(async () => metadata.resolve(undefined))
    for (const remote of remotes) {
        const name = await screen.findByText(remote.name)
        expect(row(`workshop-${remote.id}`).contains(name)).toBe(true)
    }
    expect(container.querySelectorAll('[aria-hidden="true"].animate-pulse')).toHaveLength(0)
    expect(rowIds()).toHaveLength(5)
})

test('moves the insertion marker with the pointer and clears it on cancel', async () => {
    await mountInstalled()
    const origin = row('root-high')
    const target = row('root-low')
    const hover = startDrag(origin)
    try {
        hover(target)
        expect(target.querySelector('.bottom-0.bg-accent.pointer-events-none')).toBeTruthy()
        expect(origin.querySelector('.bg-accent.pointer-events-none')).toBeNull()
    } finally {
        fireEvent.keyDown(window, { key: 'Escape' })
    }
    expect(target.querySelector('.bg-accent.pointer-events-none')).toBeNull()
    expect(document.body.style.cursor).toBe('')
    expect(rowIds()).toEqual(['root-high', 'root-low', 'hud-main'])
})

test('search shows matches and their ancestors and restores the collapsed folder', async () => {
    await mountInstalled({ collapsed: true })
    expect(rowIds()).toEqual(['root-high', 'root-low'])
    const input = screen.getByPlaceholderText('Search mods...')
    fireEvent.change(input, { target: { value: 'hUd' } })
    expect(rowIds()).toEqual(['hud-main'])
    expect(screen.getByText('Collections')).toBeTruthy()
    expect(screen.getByText('Interface')).toBeTruthy()

    fireEvent.change(input, { target: { value: '' } })
    expect(rowIds()).toEqual(['root-high', 'root-low'])
    expect(screen.queryByText('Interface')).toBeNull()
})

test('Manage Files opens for the group and lists both installed files', async () => {
    await mountInstalled()
    const group = within(row('hud-main'))
    fireEvent.click(row('hud-main').querySelector('button:has(.lucide-more-vertical)')!)
    fireEvent.click(group.getByRole('button', { name: 'Manage files' }))
    const dialog = within(await screen.findByRole('dialog', { name: 'Custom HUD' }))
    expect(dialog.getByText('hud-main.pak')).toBeTruthy()
    expect(dialog.getByText('hud-extra.pak')).toBeTruthy()
})

test('only renders rows whose metadata, loading state or drop indicator changes', async () => {
    const rendered: string[] = []
    vi.doMock('../src/components/InstalledModItem', async (importOriginal: <M>() => Promise<M>) => {
        const { InstalledModItem } =
            await importOriginal<typeof import('../src/components/InstalledModItem')>()
        return {
            InstalledModItem: (props: Parameters<typeof InstalledModItem>[0]) => {
                rendered.push(props.mods[0].uid)
                return InstalledModItem(props)
            },
        }
    })

    const { api, metadata, remotes } = await mountInstalled({ workshop: true })
    rendered.length = 0
    await act(async () => metadata.resolve(undefined))
    for (const remote of remotes) await screen.findByText(remote.name)
    expect.soft([...rendered].sort()).toEqual(remotes.map(({ id }) => `workshop-${id}`).sort())

    const pending = deferred<void>()
    vi.spyOn(api, 'disableMod').mockReturnValue(pending.promise)
    rendered.length = 0
    fireEvent.click(toggle('root-high'))
    expect(toggle('root-high').disabled).toBe(true)
    expect.soft(rendered).toEqual(['root-high'])
    await act(async () => pending.resolve(undefined))

    const hover = startDrag(row('root-high'))
    try {
        rendered.length = 0
        hover(row('root-low'))
        expect.soft(rendered).toEqual(['root-low'])

        rendered.length = 0
        hover(row('root-low'))
        expect.soft(rendered).toEqual([])

        rendered.length = 0
        hover(row('hud-main'))
        expect.soft([...rendered].sort()).toEqual(['hud-main', 'root-low'])
    } finally {
        fireEvent.pointerCancel(window)
    }
})

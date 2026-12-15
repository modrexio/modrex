// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import type { ReactNode } from 'react'
import type { InstalledMod, ModSummary } from '../../../shared/types'

vi.mock('./Tooltip', () => ({
    Tooltip: ({ children }: { children: ReactNode }) => children,
}))
vi.mock('../hooks/useThumbnail', () => ({ useThumbnail: () => null }))
vi.mock('../../../../assets/icons/nexusmods.svg?react', () => ({ default: () => null }))

import { SmallModThumbnail } from './RestrictedThumbnail'
import { ModCard } from './ModCard'
import { t } from '../i18n'

afterEach(cleanup)

const mod: ModSummary = {
    id: 59255,
    name: 'PAYDAY 3 MOD LOADER',
    desc: '',
    short_desc: '',
    legacy_markup: false,
    downloads: 6000,
    likes: 103,
    views: 8300,
    published_at: '',
    bumped_at: '',
    category_id: 0,
    has_download: true,
    disable_mod_managers: null,
    download_type: null,
    thumbnail: null,
    user: { id: 1, name: 'Nadz', donation_url: null, avatar: null, avatar_has_thumb: null },
}

function record(overrides: Partial<InstalledMod>): InstalledMod {
    return {
        uid: 'pdml',
        installId: 'pdml',
        id: -7,
        name: 'PDML',
        version: '1',
        filename: 'PDML',
        enabled: true,
        installedAt: '',
        source: 'modworkshop',
        remoteId: String(mod.id),
        ...overrides,
    }
}

function renderCard(installed: InstalledMod | undefined, summary = mod, onOpen = vi.fn()) {
    return render(
        <ModCard
            mod={summary}
            installed={installed}
            loaderInstalled
            onOpen={onOpen}
            onInstall={() => {}}
            onUninstall={() => {}}
            onEnable={() => {}}
            onDisable={() => {}}
            loading={false}
            gamePath="C:/game"
            showMeta
        />
    )
}

it('shows a loader tracked as a mod with the controls of a mod, not a presence label', () => {
    renderCard(record({ location: 'plugins' }))
    expect(screen.getByRole('switch')).toBeTruthy()
    expect(screen.queryByText(t('detail.deps.statusInstalled'))).toBeNull()
})

it('keeps the presence label for a detected loader, which cannot be toggled', () => {
    renderCard(record({ uid: 'loader:ue4ss', location: 'loader:ue4ss' }))
    expect(screen.getByText(t('detail.deps.statusInstalled'))).toBeTruthy()
    expect(screen.queryByRole('switch')).toBeNull()
})

it('keeps the presence label for a loader with no record', () => {
    renderCard(undefined)
    expect(screen.getByText(t('detail.deps.statusInstalled'))).toBeTruthy()
    expect(screen.queryByRole('button', { name: t('common.install') })).toBeNull()
})

it('shows the author and no version, which only feeds update checks', () => {
    renderCard(undefined, { ...mod, display_version: '3.11' })
    expect(screen.queryByText('3.11')).toBeNull()
    expect(screen.getByText('Nadz')).toBeTruthy()
})

it('uses the blurred Nexus preview until reveal without opening the card', () => {
    const onOpen = vi.fn()
    const file = 'https://example.com/original.jpg'
    const blurred = 'https://example.com/blurred.jpg'
    const { container } = renderCard(
        undefined,
        {
            ...mod,
            adult_content: true,
            thumbnail_blurred_url: blurred,
            thumbnail: { file, has_thumb: null },
        },
        onOpen
    )
    const image = container.querySelector('img')!
    expect(image.src).toBe(blurred)
    fireEvent.click(screen.getByRole('button', { name: t('nexus.revealImage') }))
    expect(image.src).toBe(file)
    expect(image.classList.contains('blur-xl')).toBe(false)
    expect(onOpen).not.toHaveBeenCalled()
})

it('keeps an unrated saved Nexus image blurred until metadata arrives', () => {
    const { container } = renderCard(record({ source: 'nexus' }), {
        ...mod,
        thumbnail: { file: 'https://example.com/saved.jpg', has_thumb: null },
    })
    expect(container.querySelector('img')?.classList.contains('blur-xl')).toBe(true)
})

it('keeps a reveal local to one mod even if the next row uses the same URL', () => {
    const rated = {
        ...mod,
        adult_content: true,
        thumbnail: { file: 'https://example.com/shared.jpg', has_thumb: null },
    }
    const { rerender } = render(<SmallModThumbnail mod={rated} source="nexus" />)
    const reveal = { name: t('nexus.revealImage') }
    fireEvent.click(screen.getByRole('button', reveal))
    expect(screen.queryByRole('button', reveal)).toBeNull()
    rerender(<SmallModThumbnail mod={{ ...rated, id: 2 }} source="nexus" />)
    expect(screen.getByRole('button', reveal)).toBeTruthy()
    rerender(<SmallModThumbnail mod={{ ...rated, adult_content: false }} source="nexus" />)
    expect(screen.queryByRole('button', reveal)).toBeNull()
})

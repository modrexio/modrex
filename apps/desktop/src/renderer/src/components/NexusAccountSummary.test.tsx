// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { cleanup, render, screen } from '@testing-library/react'

const nexusAccount = vi.hoisted(() => vi.fn())
vi.mock('../api', () => ({ api: { nexusAccount } }))
vi.mock('@tauri-apps/plugin-log', () => ({ error: vi.fn() }))

import { t } from '../i18n'
import { resetNexusMembership } from '../nexusMembership'
import { NexusAccountSummary } from './NexusAccountSummary'

beforeEach(() => resetNexusMembership())
afterEach(cleanup)

it('shows the account avatar and name beside its membership', async () => {
    nexusAccount.mockResolvedValue({
        membership: 'free',
        name: 'Tannin42',
        avatar: 'https://avatars.nexusmods.com/3386513/100',
    })
    render(<NexusAccountSummary />)
    expect(await screen.findByText('Tannin42')).toBeTruthy()
    const avatar = screen.getByRole<HTMLImageElement>('img', { name: 'Tannin42' })
    expect(avatar.getAttribute('src')).toBe('https://avatars.nexusmods.com/3386513/100')
    expect(screen.getByText(t('settings.nexusAccount.signedIn'))).toBeTruthy()
    expect(screen.getByText(t('settings.nexusAccount.membership.free'))).toBeTruthy()
})

it('leaves out the avatar and name when the lookup fails', async () => {
    nexusAccount.mockRejectedValue('userinfo HTTP 503')
    render(<NexusAccountSummary />)
    expect(await screen.findByText(t('settings.nexusAccount.membership.unknown'))).toBeTruthy()
    expect(screen.queryByRole('img')).toBeNull()
    expect(screen.getByText(t('settings.nexusAccount.signedIn'))).toBeTruthy()
})

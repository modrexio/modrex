import { describe, expect, it } from 'vitest'
import { describeNexusError } from './nexusErrors'
import { t } from './i18n'

describe('describeNexusError', () => {
    it('turns the failures a user can act on into readable messages', () => {
        expect(describeNexusError('nexus API 429: search')).toBe(t('nexus.errors.rateLimited'))
        expect(describeNexusError('nexus API 503: mod 12')).toBe(t('nexus.errors.unavailable'))
        expect(
            describeNexusError(
                'nexus: 403 — this endpoint may require Premium, or the credentials are invalid'
            )
        ).toBe(t('nexus.errors.forbidden'))
        expect(describeNexusError(new Error('nexus oauth: sign in required'))).toBe(
            t('nexus.errors.signInRequired')
        )
        expect(describeNexusError('nexus oauth: missing code param')).toBe(
            t('nexus.errors.signInInterrupted')
        )
        // The backend drops a callback that matches no sign-in without reporting it, so any
        // such message that does arrive is shown as it is.
        expect(describeNexusError('nexus oauth: state mismatch')).toBe(
            'nexus oauth: state mismatch'
        )
        expect(describeNexusError('nexus oauth: token exchange failed (400 Bad Request)')).toBe(
            'nexus oauth: token exchange failed (400 Bad Request)'
        )
        expect(describeNexusError("nxm: no game path configured for 'pd3'")).toBe(
            t('nexus.errors.noGamePath')
        )
        expect(describeNexusError('nexus graphql error: [{"message":"x"}]')).toBe(
            t('nexus.errors.unexpectedResponse')
        )
    })

    it('shows an unknown failure as it is', () => {
        expect(describeNexusError('nexus API 404: mod 12')).toBe('nexus API 404: mod 12')
        expect(describeNexusError('disk full')).toBe('disk full')
    })
})

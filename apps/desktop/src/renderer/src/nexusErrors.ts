import { t } from './i18n'

// The backend reports Nexus failures as developer strings (nexus.rs, nexus_oauth.rs,
// nxm.rs). These are the ones a user can act on, matched on prefixes those files keep
// stable. Anything else is shown as it is, since hiding an unknown failure behind a
// generic message would make it impossible to report.
const KNOWN_FAILURES: { pattern: RegExp; key: Parameters<typeof t>[0] }[] = [
    { pattern: /^nexus API 429\b/, key: 'nexus.errors.rateLimited' },
    { pattern: /^nexus API 5\d\d\b/, key: 'nexus.errors.unavailable' },
    { pattern: /^nexus API 408\b/, key: 'nexus.errors.unavailable' },
    { pattern: /^nexus: 403\b/, key: 'nexus.errors.forbidden' },
    { pattern: /^nexus oauth: sign in required/, key: 'nexus.errors.signInRequired' },
    { pattern: /^nexus oauth: session expired/, key: 'nexus.errors.sessionExpired' },
    {
        pattern:
            /^nexus oauth: (state mismatch|missing (code|state) param|invalid callback|no sign-in in progress)/,
        key: 'nexus.errors.signInInterrupted',
    },
    { pattern: /^nxm: no game path configured/, key: 'nexus.errors.noGamePath' },
    { pattern: /^nexus graphql error/, key: 'nexus.errors.unexpectedResponse' },
    { pattern: /^nexus: malformed graphql/, key: 'nexus.errors.unexpectedResponse' },
]

export function describeNexusError(error: unknown): string {
    const text = error instanceof Error ? error.message : String(error)
    const known = KNOWN_FAILURES.find(({ pattern }) => pattern.test(text))
    return known ? t(known.key) : text
}

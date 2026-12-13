import { useEffect } from 'react'
import { nexusMembership, useNexusMembership } from '../nexusMembership'
import { t } from '../i18n'

const LABELS = {
    premium: 'settings.nexusAccount.membership.premium',
    free: 'settings.nexusAccount.membership.free',
    unknown: 'settings.nexusAccount.membership.unknown',
} as const

export function NexusMembershipStatus() {
    const membership = useNexusMembership()
    useEffect(() => {
        void nexusMembership()
    }, [])
    if (membership === null) return null
    return <span className="text-xs text-text-muted">{t(LABELS[membership])}</span>
}

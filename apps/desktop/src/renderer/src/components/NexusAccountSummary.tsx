import { useEffect } from 'react'
import { nexusMembership, useNexusMembership, useNexusProfile } from '../nexusMembership'
import { t } from '../i18n'

const LABELS = {
    premium: 'settings.nexusAccount.membership.premium',
    free: 'settings.nexusAccount.membership.free',
    unknown: 'settings.nexusAccount.membership.unknown',
} as const

/** The signed-in Nexus account: its avatar and name, and what its membership allows. */
export function NexusAccountSummary() {
    const membership = useNexusMembership()
    const profile = useNexusProfile()
    useEffect(() => {
        void nexusMembership()
    }, [])
    return (
        <div className="flex items-center gap-3 min-w-0">
            {profile?.avatar && (
                <img
                    src={profile.avatar}
                    alt={profile.name ?? ''}
                    className="w-9 h-9 rounded-md object-cover shrink-0"
                />
            )}
            <div className="flex flex-col gap-0.5 min-w-0">
                {profile?.name && (
                    <span className="text-sm font-medium text-text truncate">{profile.name}</span>
                )}
                <span className="text-xs text-success-text">
                    {t('settings.nexusAccount.signedIn')}
                </span>
                {membership !== null && (
                    <span className="text-xs text-text-muted">{t(LABELS[membership])}</span>
                )}
            </div>
        </div>
    )
}

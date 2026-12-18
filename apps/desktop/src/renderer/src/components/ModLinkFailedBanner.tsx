import { TriangleAlert } from 'lucide-react'
import { api, type OpenModFailure } from '../api'
import { t } from '../i18n'
import { Button } from './ui/Button'

const messages = {
    invalid: 'modLink.invalid',
    notFound: 'modLink.notFound',
    unsupportedGame: 'modLink.unsupportedGame',
    unreachable: 'modLink.unreachable',
    unreadable: 'modLink.unreadable',
} as const satisfies Record<OpenModFailure, string>

// A badge link is a click the user is waiting on, so a link that cannot open says why
// instead of leaving whatever page was already showing.
export function ModLinkFailedBanner({
    reason,
    page,
    onDismiss,
}: {
    reason: OpenModFailure
    page: string | null
    onDismiss: () => void
}) {
    return (
        <div className="shrink-0 flex items-center justify-between gap-4 px-4 py-2 bg-warning/10 border-b border-warning/30 text-xs text-warning">
            <div className="flex items-center gap-2 min-w-0">
                <TriangleAlert className="w-3.5 h-3.5 shrink-0" />
                <span role="alert">{t(messages[reason])}</span>
            </div>
            <div className="flex items-center gap-3 shrink-0">
                {page && (
                    <Button variant="warning" size="sm" onClick={() => void api.openExternal(page)}>
                        {t('modLink.openPage')}
                    </Button>
                )}
                <Button variant="ghost" size="sm" onClick={onDismiss}>
                    {t('common.dismiss')}
                </Button>
            </div>
        </div>
    )
}

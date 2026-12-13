import { TriangleAlert } from 'lucide-react'
import { Button } from './ui/Button'
import { dismissNexusHandoffProblem, useNexusHandoffProblem } from '../nexusHandoff'
import { t } from '../i18n'

export function NexusHandoffBanner() {
    const problem = useNexusHandoffProblem()
    if (problem === null) return null

    return (
        <div className="shrink-0 flex items-center justify-between gap-4 px-4 py-2 bg-warning/10 border-b border-warning/30 text-xs text-warning">
            <div className="flex items-center gap-2 min-w-0">
                <TriangleAlert className="w-3.5 h-3.5 shrink-0" />
                <span className="truncate" aria-live="polite">
                    {problem}
                </span>
            </div>
            <Button variant="ghost" size="sm" onClick={dismissNexusHandoffProblem}>
                {t('common.dismiss')}
            </Button>
        </div>
    )
}

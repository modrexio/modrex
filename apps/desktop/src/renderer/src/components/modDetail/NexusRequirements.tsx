import { ExternalLink } from 'lucide-react'
import type { InstalledMod, NexusRequirement } from '../../../../shared/types'
import { Button } from '../ui/Button'
import { t } from '../../i18n'
import { api } from '../../api'
import { offsiteDepHost } from '../../deps'

// The mods a Nexus page lists as required. They stay apart from DepsTab, whose rows,
// installs and loader checks all read ModWorkshop ids.
export function NexusRequirements({
    requirements,
    installed,
    onOpenNexusDetail,
}: {
    requirements: NexusRequirement[]
    installed: InstalledMod[]
    onOpenNexusDetail?: (modId: number) => void
}) {
    return (
        <section>
            <h2 className="text-sm font-semibold mb-3 text-text">
                {t('detail.deps.dependencies')}
            </h2>
            <div className="flex flex-col gap-2">
                {requirements.map((requirement, i) => (
                    <RequirementRow
                        key={`${requirement.mod_id ?? requirement.url ?? 'other'}:${i}`}
                        requirement={requirement}
                        installed={installed}
                        onOpenNexusDetail={onOpenNexusDetail}
                    />
                ))}
            </div>
        </section>
    )
}

function RequirementRow({
    requirement,
    installed,
    onOpenNexusDetail,
}: {
    requirement: NexusRequirement
    installed: InstalledMod[]
    onOpenNexusDetail?: (modId: number) => void
}) {
    const { mod_id: modId, url } = requirement
    const isInstalled =
        modId !== null &&
        installed.some((mod) => mod.source === 'nexus' && mod.remoteId === String(modId))
    const where = url
        ? offsiteDepHost(url)
        : requirement.other_game
          ? t('detail.deps.otherGame')
          : null
    return (
        <div className="flex items-center gap-3 px-4 py-3 rounded-lg bg-surface-hover border border-border">
            <div className="min-w-0 flex-1">
                <div className="text-sm font-medium truncate">{requirement.name}</div>
                <div className="text-xs text-text-subtle mt-0.5">
                    {modId !== null && (
                        <span className={isInstalled ? 'text-success-text' : 'text-danger-text'}>
                            {isInstalled
                                ? t('detail.deps.statusInstalled')
                                : t('detail.deps.statusMissing')}
                        </span>
                    )}
                    {where}
                </div>
                {requirement.notes && (
                    <div className="text-xs text-text-subtle mt-1 whitespace-pre-line">
                        {requirement.notes}
                    </div>
                )}
            </div>
            {modId !== null && onOpenNexusDetail && (
                <Button
                    variant="secondary"
                    size="md"
                    onClick={() => onOpenNexusDetail(modId)}
                    className="shrink-0"
                >
                    {t('detail.deps.openMod')}
                </Button>
            )}
            {url && (
                <Button
                    variant="secondary"
                    size="md"
                    onClick={() => api.openExternal(url)}
                    className="shrink-0"
                >
                    <ExternalLink className="w-3.5 h-3.5" />
                    {t('common.openLink')}
                </Button>
            )}
        </div>
    )
}

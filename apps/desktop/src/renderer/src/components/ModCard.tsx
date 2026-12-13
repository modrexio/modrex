import { restrictedImage, RestrictedThumbnail } from './RestrictedThumbnail'
import { useState } from 'react'
import { Download, Heart, Eye, Clock, Trash2, RotateCcw, Image as ImageIcon } from 'lucide-react'
import { Toggle } from './Toggle'
import type { InstalledMod, ModSummary } from '../../../shared/types'
import { t } from '../i18n'
import { Tooltip } from './Tooltip'
import { useThumbnail } from '../hooks/useThumbnail'
import { Button } from './ui/Button'
import { ProgressLine } from './ui/ProgressLine'
import { isLoader } from '../hooks/installedUtils'
import { formatCount, formatRelativeTime } from './modDetail/format'
import { hasCatalogLink } from '../hooks/installedUtils'
import NexusIcon from '../../../../assets/icons/nexusmods.svg?react'

interface Props {
    mod: ModSummary
    installed: InstalledMod | undefined
    sourceLabel?: string
    // Names the other locations an installed mod also has files in.
    locationNote?: string
    loaderInstalled?: boolean
    onOpen: () => void
    onInstall: () => void
    onUninstall: () => void
    onEnable: () => void
    onDisable: () => void
    onReinstall?: () => void
    onReviewResource?: () => void
    onPrefetch?: () => void
    loading: boolean
    loadingLabel?: string
    gamePath: string | null
    progress?: { downloaded: number; total: number } | null
    showMeta?: boolean
}

export function ModCard({
    mod,
    installed,
    sourceLabel,
    locationNote,
    loaderInstalled,
    onOpen,
    onInstall,
    onUninstall,
    onEnable,
    onDisable,
    onReinstall,
    onReviewResource,
    onPrefetch,
    loading,
    loadingLabel,
    gamePath,
    progress = null,
    showMeta = false,
}: Props) {
    const restricted = restrictedImage(mod)
    const thumbSrc = useThumbnail(restricted ? null : mod.thumbnail?.file, 'card')
    // Sources known at mount stay visible. Sources resolved later fade in on decode.
    const [thumbLoaded, setThumbLoaded] = useState(() => thumbSrc !== null)
    const [installedAtMount] = useState(() => !!installed)
    const needsResourceReview =
        installed?.resourceStatus === 'diverged' || installed?.resourceStatus === 'blocked'
    const canAct = !!gamePath && !loading && !needsResourceReview

    const progressPct =
        loading && progress && progress.total > 0
            ? Math.round((progress.downloaded / progress.total) * 100)
            : null

    return (
        <div
            className="h-full bg-surface-raised border border-border rounded-lg overflow-hidden flex flex-col transition-colors hover:border-accent/25"
            onMouseEnter={onPrefetch}
        >
            <div className="cursor-pointer group relative" onClick={onOpen}>
                {restricted ? (
                    <RestrictedThumbnail image={restricted} className="w-full h-36" />
                ) : thumbSrc ? (
                    <img
                        src={thumbSrc}
                        alt={mod.name}
                        loading="lazy"
                        ref={(el) => {
                            if (el?.complete) setThumbLoaded(true)
                        }}
                        onLoad={() => setThumbLoaded(true)}
                        className={`w-full h-36 object-cover transition-[filter,opacity] ${thumbLoaded ? '' : 'opacity-0'}${installed && !installed.enabled ? ' grayscale' : ''}`}
                    />
                ) : (
                    <div className="w-full h-36 bg-surface-hover flex items-center justify-center">
                        {installed?.source === 'nexus' ? (
                            <NexusIcon className="w-8 h-8 text-text-subtle" />
                        ) : (
                            <ImageIcon className="w-8 h-8 text-text-subtle" aria-hidden="true" />
                        )}
                        <span className="sr-only">{t('common.noImage')}</span>
                    </div>
                )}
                <div className="px-3 pt-3 pb-1 flex flex-col gap-1 min-h-[76px]">
                    <h3 className="text-sm font-semibold leading-[20px] line-clamp-2 group-hover:text-accent-bright transition-colors">
                        {mod.name}
                    </h3>
                    <p className="flex gap-2 text-xs leading-4 text-text-muted">
                        <span className={mod.display_version ? 'truncate' : undefined}>
                            {mod.user.name}
                        </span>
                        {mod.display_version && (
                            <span
                                className="ml-auto max-w-1/2 shrink-0 truncate"
                                title={mod.display_version}
                            >
                                {mod.display_version}
                            </span>
                        )}
                    </p>
                    {locationNote && (
                        <p className="text-xs leading-4 text-text-subtle truncate">
                            {locationNote}
                        </p>
                    )}
                    {installed?.deployment && (
                        <p className="text-xs text-accent mt-1">
                            {t(`resources.${installed.deployment}`)}
                        </p>
                    )}
                    {needsResourceReview && (
                        <p className="text-xs text-warning mt-1">
                            {t(
                                installed?.resourceStatus === 'blocked'
                                    ? 'resources.status.blocked'
                                    : 'resources.status.diverged'
                            )}
                            {!onReviewResource && <> {t('resources.status.reviewInInstalled')}</>}
                        </p>
                    )}
                </div>
            </div>

            <div className="px-3 pb-3 pt-2 flex items-center justify-between mt-auto">
                <div className="flex items-center">
                    {installed && !showMeta ? (
                        <span className="text-xs text-text-subtle">{sourceLabel}</span>
                    ) : (
                        <div className="flex items-center gap-3 text-xs text-text-subtle">
                            {mod.likes > 0 && (
                                <span className="flex items-center gap-1">
                                    <Heart className="w-3 h-3" />
                                    {formatCount(mod.likes)}
                                </span>
                            )}
                            {mod.downloads > 0 && (
                                <span className="flex items-center gap-1">
                                    <Download className="w-3 h-3" />
                                    {formatCount(mod.downloads)}
                                </span>
                            )}
                            {mod.views > 0 && (
                                <span className="flex items-center gap-1">
                                    <Eye className="w-3 h-3" />
                                    {formatCount(mod.views)}
                                </span>
                            )}
                            {mod.bumped_at && (
                                <span className="flex items-center gap-1">
                                    <Clock className="w-3 h-3" />
                                    {formatRelativeTime(mod.bumped_at)}
                                </span>
                            )}
                        </div>
                    )}
                </div>
                {/* A loader tracked as a mod (PDML) has a record, and its controls below
                    already say it is installed. */}
                {loaderInstalled && (!installed || isLoader(installed)) && (
                    <span className="text-xs text-success-text">
                        {t('detail.deps.statusInstalled')}
                    </span>
                )}
                {!installed && !loaderInstalled && (
                    <Button
                        variant="accent"
                        size="sm"
                        disabled={!canAct || !mod.has_download || !!mod.disable_mod_managers}
                        title={
                            mod.disable_mod_managers ? t('common.modManagerDisabled') : undefined
                        }
                        onClick={onInstall}
                    >
                        {!loading && <Download className="w-3.5 h-3.5" />}
                        {loading
                            ? (loadingLabel ??
                              (progressPct !== null
                                  ? `${progressPct}%`
                                  : progress
                                    ? t('common.downloading')
                                    : t('common.installing')))
                            : t('common.install')}
                    </Button>
                )}
                {installed && (
                    <div
                        className={`flex items-center gap-2 ${installedAtMount ? '' : 'animate-installed-in'}`}
                    >
                        {loading && loadingLabel && (
                            <span className="text-xs text-accent" role="status">
                                {loadingLabel}
                            </span>
                        )}
                        {needsResourceReview && onReviewResource && (
                            <Button
                                variant="secondary"
                                size="sm"
                                disabled={loading}
                                onClick={onReviewResource}
                            >
                                {t('resources.recovery.review')}
                            </Button>
                        )}
                        {installed.missing && (
                            <>
                                <span className="text-xs text-warning bg-warning/10 border border-warning/30 px-2 py-0.5 rounded">
                                    {t('common.fileMissing')}
                                </span>
                                {hasCatalogLink(installed) &&
                                    (!installed.source || installed.source === 'modworkshop') && (
                                        <Tooltip content={t('common.reinstall')}>
                                            <button
                                                disabled={!canAct}
                                                onClick={onReinstall}
                                                className="p-1.5 rounded bg-warning/20 hover:bg-warning/30 border border-warning/30 text-warning disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                                            >
                                                <RotateCcw className="w-3.5 h-3.5" />
                                            </button>
                                        </Tooltip>
                                    )}
                            </>
                        )}
                        {installed.archiveBroken && (
                            <>
                                <span className="text-xs text-warning bg-warning/10 border border-warning/30 px-2 py-0.5 rounded">
                                    {t('common.zipArchiveBroken')}
                                </span>
                                <button
                                    disabled={!canAct}
                                    onClick={onReinstall}
                                    className="text-xs px-2 py-0.5 rounded bg-warning/20 hover:bg-warning/30 border border-warning/30 text-warning disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                                >
                                    {t('common.fix')}
                                </button>
                            </>
                        )}
                        {/* A loader has no enabled state to flip: it is a hook next to the
                            game, present or not. Removing it is still the user's to do. */}
                        {!needsResourceReview && !isLoader(installed) && (
                            <Toggle
                                checked={installed.enabled}
                                onChange={(v) => (v ? onEnable() : onDisable())}
                                disabled={!canAct || !!installed.missing}
                            />
                        )}
                        {!needsResourceReview && (
                            <Tooltip content={t('common.remove')}>
                                <Button
                                    variant="danger"
                                    size="icon-md"
                                    disabled={!canAct}
                                    onClick={onUninstall}
                                >
                                    <Trash2 className="w-3.5 h-3.5" />
                                </Button>
                            </Tooltip>
                        )}
                    </div>
                )}
            </div>

            {loading && progress !== null && <ProgressLine progress={progress} />}
        </div>
    )
}

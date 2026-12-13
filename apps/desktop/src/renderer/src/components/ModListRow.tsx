import { restrictedImage, RestrictedThumbnail } from './RestrictedThumbnail'
import { useState } from 'react'
import type { ReactNode } from 'react'
import { Button } from './ui/Button'
import { ProgressLine } from './ui/ProgressLine'
import { isLoader } from '../hooks/installedUtils'
import { Trash2, RotateCcw, Image as ImageIcon } from 'lucide-react'
import { Toggle } from './Toggle'
import type { InstalledMod, ModSummary } from '../../../shared/types'
import { t } from '../i18n'
import { Tooltip } from './Tooltip'
import { useThumbnail } from '../hooks/useThumbnail'
import { hasCatalogLink } from '../hooks/installedUtils'
import NexusIcon from '../../../../assets/icons/nexusmods.svg?react'

interface Props {
    mod: ModSummary
    installed: InstalledMod
    sourceLabel?: string
    // Names the other locations this mod also has files in.
    locationNote?: string
    gamePath: string | null
    loading: boolean
    loadingLabel?: string
    progress?: { downloaded: number; total: number } | null
    isDragging?: boolean
    onOpen: () => void
    onUninstall: () => void
    onEnable: () => void
    onDisable: () => void
    onReinstall?: () => void
    onReviewResource?: () => void
    optionsButton?: ReactNode
}

export function ModListRow({
    mod,
    installed,
    sourceLabel,
    locationNote,
    gamePath,
    loading,
    loadingLabel,
    progress = null,
    isDragging,
    onOpen,
    onUninstall,
    onEnable,
    onDisable,
    onReinstall,
    onReviewResource,
    optionsButton,
}: Props) {
    const restricted = restrictedImage(mod)
    const thumbSrc = useThumbnail(restricted ? null : mod.thumbnail?.file)
    // Sources known at mount stay visible. Sources resolved later fade in on decode.
    const [thumbLoaded, setThumbLoaded] = useState(() => thumbSrc !== null)
    const needsResourceReview =
        installed.resourceStatus === 'diverged' || installed.resourceStatus === 'blocked'
    const canAct = !!gamePath && !loading && !needsResourceReview

    return (
        <div className="group relative rounded-lg border bg-surface-raised border-border hover:border-accent/25 transition-colors">
            <div
                className={`flex items-stretch transition-opacity ${isDragging || loading ? 'opacity-40' : 'opacity-100'}`}
            >
                <div
                    onClick={onOpen}
                    className="relative shrink-0 w-28 h-24 bg-surface-hover cursor-pointer rounded-l-lg overflow-hidden"
                >
                    {restricted ? (
                        <RestrictedThumbnail image={restricted} className="w-full h-full" />
                    ) : thumbSrc ? (
                        <img
                            src={thumbSrc}
                            alt=""
                            loading="lazy"
                            ref={(el) => {
                                if (el?.complete) setThumbLoaded(true)
                            }}
                            onLoad={() => setThumbLoaded(true)}
                            className={`w-full h-full object-cover transition-[filter,opacity] ${thumbLoaded ? '' : 'opacity-0'} ${!installed.enabled ? 'grayscale group-hover:grayscale-0' : 'group-hover:brightness-110'}`}
                        />
                    ) : (
                        <div className="w-full h-full flex items-center justify-center">
                            {installed.source === 'nexus' ? (
                                <NexusIcon className="w-6 h-6 text-text-subtle" />
                            ) : (
                                <ImageIcon
                                    className="w-6 h-6 text-text-subtle"
                                    aria-hidden="true"
                                />
                            )}
                            <span className="sr-only">{t('common.noImage')}</span>
                        </div>
                    )}
                </div>

                <div
                    role="button"
                    tabIndex={0}
                    onClick={onOpen}
                    onKeyDown={(e) => {
                        if (e.key !== 'Enter' && e.key !== ' ') return
                        e.preventDefault()
                        onOpen()
                    }}
                    className="flex-1 min-w-0 text-left px-5 py-4 cursor-pointer"
                >
                    <p className="text-sm font-bold leading-snug truncate group-hover:text-accent-bright transition-colors">
                        {mod.name}
                    </p>
                    <p className="text-xs text-text-muted mt-0.5 truncate">By {mod.user.name}</p>
                    {installed.deployment && (
                        <p className="text-xs text-accent mt-1">
                            {t(`resources.${installed.deployment}`)}
                        </p>
                    )}
                    {(installed.resourceStatus === 'diverged' ||
                        installed.resourceStatus === 'blocked') && (
                        <p className="text-xs text-warning mt-1">
                            {t(`resources.status.${installed.resourceStatus}`)}
                        </p>
                    )}
                    <p className="text-xs text-text-subtle mt-1 tabular-nums">
                        {sourceLabel ? `${sourceLabel} · ${installed.version}` : installed.version}
                        {locationNote && ` · ${locationNote}`}
                    </p>
                    {loading && loadingLabel && (
                        <p className="text-xs text-accent mt-1" role="status">
                            {loadingLabel}
                        </p>
                    )}
                </div>

                <div className="flex items-center gap-2 px-4 shrink-0">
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
                                            className="p-2 rounded bg-warning/20 hover:bg-warning/30 border border-warning/30 text-warning disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                                        >
                                            <RotateCcw className="w-4 h-4" />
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
                    {/* A loader has no enabled state to flip: it is a hook next to the game,
                        present or not. Removing it is still the user's to do. */}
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
                                className="p-2"
                            >
                                <Trash2 className="w-4 h-4" />
                            </Button>
                        </Tooltip>
                    )}
                    {optionsButton}
                </div>
            </div>
            {loading && progress !== null && (
                <ProgressLine
                    progress={progress}
                    className="absolute bottom-0 left-0 right-0 rounded-b-lg overflow-hidden"
                />
            )}
        </div>
    )
}

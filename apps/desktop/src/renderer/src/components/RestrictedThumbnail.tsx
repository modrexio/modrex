import { useState } from 'react'
import { Eye, Image as ImageIcon } from 'lucide-react'
import NexusIcon from '../../../../assets/icons/nexusmods.svg?react'
import type { InstalledMod, ModSummary } from '../../../shared/types'
import { useThumbnail } from '../hooks/useThumbnail'
import { t } from '../i18n'
import { Button } from './ui/Button'
import { Tooltip } from './Tooltip'

export function restrictedImage(mod: ModSummary | null | undefined) {
    if (!mod?.thumbnail) return null
    const { file } = mod.thumbnail
    // Saved Nexus installs can carry an absolute URL without a content rating.
    const unrated = mod.adult_content == null && file.startsWith('https://')
    if (!mod.adult_content && !unrated) return null
    return { file, blurred: mod.thumbnail_blurred_url, id: mod.id }
}

/** Whether a Nexus mod's own text must blur its pictures. Nexus rates every mod it serves,
 * so a missing rating is treated as adult, like an unrated thumbnail above. */
export function restrictsNexusImages(mod: ModSummary | null | undefined): boolean {
    return mod?.adult_content !== false
}

export function RestrictedThumbnail({
    image,
    className,
    compact = false,
}: {
    image: NonNullable<ReturnType<typeof restrictedImage>>
    className: string
    compact?: boolean
}) {
    const [revealed, setRevealed] = useState<string>()
    const identity = `${image.id}:${image.file}`
    const hidden = revealed !== identity
    return (
        <div className={`relative overflow-hidden bg-surface-active ${className}`}>
            <img
                src={hidden && image.blurred ? image.blurred : image.file}
                alt=""
                loading="lazy"
                draggable={false}
                className={`w-full h-full object-cover ${hidden ? 'blur-xl scale-110 pointer-events-none' : ''}`}
            />
            {hidden && (
                <div className="absolute inset-0 flex items-center justify-center">
                    <Tooltip content={t('nexus.revealImage')} disabled={!compact}>
                        <Button
                            size={compact ? 'icon' : 'sm'}
                            aria-label={t('nexus.revealImage')}
                            className="focus-visible:ring-2 focus-visible:ring-accent"
                            onClick={(event) => {
                                event.stopPropagation()
                                setRevealed(identity)
                            }}
                        >
                            <Eye className="w-4 h-4" />
                            {!compact && t('nexus.revealImage')}
                        </Button>
                    </Tooltip>
                </div>
            )}
        </div>
    )
}

export function SmallModThumbnail({
    mod,
    source,
}: {
    mod?: ModSummary
    source?: InstalledMod['source']
}) {
    const image = restrictedImage(mod)
    const src = useThumbnail(image ? null : mod?.thumbnail?.file)
    if (image)
        return <RestrictedThumbnail image={image} compact className="w-9 h-9 rounded shrink-0" />
    return (
        <div className="w-9 h-9 rounded shrink-0 bg-surface-active overflow-hidden flex items-center justify-center">
            {src ? (
                <img src={src} alt="" className="w-full h-full object-cover" />
            ) : source === 'nexus' ? (
                <NexusIcon className="w-4 h-4 text-text-subtle" />
            ) : (
                <ImageIcon className="w-4 h-4 text-text-subtle" aria-hidden="true" />
            )}
        </div>
    )
}

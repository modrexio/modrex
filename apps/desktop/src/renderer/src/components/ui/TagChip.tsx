import type { ModTag } from '../../../../shared/types'
import { cn } from '../../lib/cn'

// A Nexus tag has no color, so it gets the neutral tokens instead of a tint.
export function TagChip({ tag, className }: { tag: ModTag; className?: string }) {
    return (
        <span
            className={cn(
                'text-xs px-2 py-0.5 rounded-[calc(12px*var(--modrex-radius-scale))] border',
                !tag.color && 'border-border text-text-muted',
                className
            )}
            style={
                tag.color
                    ? {
                          borderColor: tag.color + '80',
                          color: tag.color,
                          backgroundColor: tag.color + '18',
                      }
                    : undefined
            }
        >
            {tag.name}
        </span>
    )
}

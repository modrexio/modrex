import { Dialog, DialogHeader } from './Dialog'
import { ScrollArea } from './ScrollArea'
import { Button } from './ui/Button'
import { t } from '../i18n'
import type { NexusMatch } from '../api'

interface Props {
    modName: string
    matches: NexusMatch[]
    onChoose: (fileId: number) => void
    onCancel: () => void
}

export function NexusMatchModal({ modName, matches, onChoose, onCancel }: Props) {
    const title = t('installed.identifyNexus.chooseTitle')
    return (
        <Dialog
            open={true}
            onOpenChange={(open) => !open && onCancel()}
            title={title}
            size="list"
            className="w-[440px]"
        >
            <DialogHeader
                title={title}
                subtitle={t('installed.identifyNexus.chooseBody', { name: modName })}
                onClose={onCancel}
            />
            <ScrollArea
                hostClassName="flex-1"
                className="overflow-y-auto px-4 py-3 flex flex-col gap-2"
            >
                {matches.map((match) => (
                    <Button
                        key={match.fileId}
                        variant="secondary"
                        size="md"
                        onClick={() => onChoose(match.fileId)}
                        className="w-full justify-start gap-2 py-2 text-left"
                    >
                        <span className="truncate">{match.name}</span>
                        <span className="shrink-0 text-text-muted">
                            {t('common.by', { name: match.author })}
                        </span>
                    </Button>
                ))}
            </ScrollArea>
        </Dialog>
    )
}

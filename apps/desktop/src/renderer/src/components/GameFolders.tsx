import { FolderOpen } from 'lucide-react'
import { Button } from './ui/Button'
import { api, type ModFolderInfo } from '../api'
import { t } from '../i18n'
import { folderLabel } from './folderLabel'
import type { GameId } from '../../../shared/types'

export function GameFolders({
    activeGame,
    modFolders,
    disabled,
}: {
    activeGame: GameId
    modFolders: ModFolderInfo[] | Error
    disabled: boolean
}) {
    return (
        <>
            <Button
                variant="secondary"
                size="md"
                disabled={disabled}
                onClick={() => api.openGameFolder(activeGame)}
            >
                <FolderOpen className="w-3.5 h-3.5" />
                {t('settings.folders.gameFolder')}
            </Button>
            {modFolders instanceof Error ? (
                <p role="alert" className="text-xs text-danger-text">
                    {t('installed.tabs.loadFailed', { error: modFolders.message })}
                </p>
            ) : (
                modFolders.map((f) => (
                    <Button
                        key={f.tag}
                        variant="secondary"
                        size="md"
                        disabled={disabled}
                        onClick={() => api.openModFolder(activeGame, f.tag)}
                    >
                        <FolderOpen className="w-3.5 h-3.5" />
                        {t('settings.folders.open', { name: folderLabel(f) })}
                    </Button>
                ))
            )}
        </>
    )
}

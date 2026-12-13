import { api } from './api'
import { beginInstall, finishInstall } from './installState'
import { nexusMembership } from './nexusMembership'

/**
 * Starts a Nexus download of one chosen file. Premium accounts download inside Modrex;
 * every other account, and any Premium download Nexus refuses, goes through the website's
 * Mod Manager Download button as before.
 */
export async function startNexusDownload(
    gameId: string,
    modId: number,
    url: string,
    fileId: number
): Promise<void> {
    if ((await nexusMembership()) !== 'premium') {
        return api.requestNexusDownload(gameId, modId, url, fileId)
    }
    const operation = beginInstall({ gameId, source: 'nexus', modId, fileId })
    try {
        const outcome = await api.nexusInstallDirect(gameId, modId, fileId)
        if (outcome === 'started') return
    } catch (error) {
        finishInstall(operation.id)
        throw error
    }
    finishInstall(operation.id)
    return api.requestNexusDownload(gameId, modId, url, fileId)
}

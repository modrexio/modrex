import { api } from './api'
import { beginInstall, finishInstall, getInstallOperations, updateInstall } from './installState'
import { nexusMembership } from './nexusMembership'

/**
 * Starts a Nexus download of one chosen file. Premium accounts download inside Modrex.
 * Every other account, and any Premium download Nexus refuses, goes through the website's
 * Mod Manager Download button.
 */
export async function startNexusDownload(
    gameId: string,
    modId: number,
    url: string,
    fileId: number
): Promise<void> {
    // Reserved before the membership lookup, so a second click while it runs finds this
    // download already busy. It waits as a website handoff would, so a link for this file
    // that arrives meanwhile takes it over, and then nothing more is started here.
    const operation = beginInstall({ gameId, source: 'nexus', modId, fileId }, 'awaitingNexus')
    const membership = await nexusMembership()
    const reserved = getInstallOperations(gameId).find((value) => value.id === operation.id)
    if (reserved?.phase !== 'awaitingNexus') return
    if (membership !== 'premium') {
        // Released and taken again by the website request in the same tick, so no other
        // click can start in between.
        finishInstall(operation.id)
        return api.requestNexusDownload(gameId, modId, url, fileId)
    }
    updateInstall(operation.id, { phase: 'preparing' })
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

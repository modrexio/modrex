import type { GameId } from '../../shared/types'
import { api, type DetectedInstall, type GameSettings } from './api'

export interface SettingsCacheEntry {
    settings: GameSettings
    installs: DetectedInstall[]
}

// Repeat visits render cached settings while detection runs in the background.
const cache = new Map<GameId, SettingsCacheEntry>()
const scans = new Map<GameId, Promise<DetectedInstall[]>>()

// Opening Settings during workspace startup must share the drive scan.
export function detectSettingsInstalls(game: GameId): Promise<DetectedInstall[]> {
    const cached = cache.get(game)
    if (cached) return Promise.resolve(cached.installs)
    const pending = scans.get(game)
    if (pending) return pending
    const scan = api.getDetectedInstalls(game).finally(() => scans.delete(game))
    scans.set(game, scan)
    return scan
}

export function getSettingsCache(game: GameId): SettingsCacheEntry | undefined {
    return cache.get(game)
}

export function setSettingsCache(game: GameId, entry: SettingsCacheEntry): void {
    cache.set(game, entry)
}

// User mutations on the settings page must patch the cache too, or the next
// remount restores the pre-mutation values until the background revalidate lands.
export function patchSettingsCache(game: GameId, patch: Partial<GameSettings>): void {
    const entry = cache.get(game)
    if (entry) cache.set(game, { ...entry, settings: { ...entry.settings, ...patch } })
}

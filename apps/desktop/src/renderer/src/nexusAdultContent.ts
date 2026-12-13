import { useSyncExternalStore } from 'react'

const key = 'modrex:nexus-include-adult'
const listeners = new Set<() => void>()

function subscribe(listener: () => void) {
    listeners.add(listener)
    return () => listeners.delete(listener)
}

export function includeAdultMods() {
    return localStorage.getItem(key) === 'true'
}

export function setIncludeAdultMods(enabled: boolean) {
    localStorage.setItem(key, String(enabled))
    for (const listener of listeners) listener()
}

export function useIncludeAdultMods() {
    return useSyncExternalStore(subscribe, includeAdultMods)
}

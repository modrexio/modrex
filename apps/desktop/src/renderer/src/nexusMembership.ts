import { useSyncExternalStore } from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import { api } from './api'

// unknown means the lookup failed. Downloads then use the website handoff, and Settings
// says so instead of silently presenting a Premium account as free.
export type Membership = 'premium' | 'free' | 'unknown'

// Asked once per sign-in. A membership change mid-session only costs the website
// handoff, since a refused direct download falls back to it.
let pending: Promise<Membership> | null = null
let known: Membership | null = null
const listeners = new Set<() => void>()

function publish(next: Membership | null) {
    known = next
    listeners.forEach((listener) => listener())
}

async function lookup(): Promise<Membership> {
    try {
        return await api.nexusMembership()
    } catch (error) {
        void logError('Nexus membership lookup failed: ' + String(error))
        return 'unknown'
    }
}

export function nexusMembership(): Promise<Membership> {
    pending ??= lookup().then((membership) => {
        // A failed lookup is asked again next time rather than remembered.
        if (membership === 'unknown') pending = null
        publish(membership)
        return membership
    })
    return pending
}

/** Forgets the answer when a session starts or ends, since it can be another account. */
export function resetNexusMembership(): void {
    pending = null
    publish(null)
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener)
    return () => listeners.delete(listener)
}

/** The membership once looked up, or null before that. */
export function useNexusMembership(): Membership | null {
    return useSyncExternalStore(subscribe, () => known)
}

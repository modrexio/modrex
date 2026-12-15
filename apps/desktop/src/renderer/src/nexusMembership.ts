import { useSyncExternalStore } from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import { api } from './api'

// unknown means the lookup failed. Downloads then use the website handoff, and Settings
// says so instead of silently presenting a Premium account as free.
type Membership = 'premium' | 'free' | 'unknown'

/** What Settings shows of the signed-in account. Nexus may omit either part. */
export interface NexusProfile {
    name: string | null
    avatar: string | null
}

interface Account {
    membership: Membership
    profile: NexusProfile | null
}

// Asked once per sign-in. A membership change mid-session only costs the website
// handoff, since a refused direct download falls back to it.
let pending: Promise<Account> | null = null
let known: Account | null = null
// Bumped on every reset. A lookup that began under an earlier session belongs to an
// account that may have signed out since, so its answer is dropped.
let session = 0
const listeners = new Set<() => void>()

function publish(next: Account | null) {
    known = next
    listeners.forEach((listener) => listener())
}

async function lookup(): Promise<Account> {
    try {
        const { membership, name, avatar } = await api.nexusAccount()
        return { membership, profile: { name, avatar } }
    } catch (error) {
        void logError('Nexus account lookup failed: ' + String(error))
        return { membership: 'unknown', profile: null }
    }
}

function account(): Promise<Account> {
    if (pending) return pending
    const askedIn = session
    pending = lookup().then((answer) => {
        if (askedIn !== session) return account()
        // A failed lookup is asked again next time rather than remembered.
        if (answer.membership === 'unknown') pending = null
        publish(answer)
        return answer
    })
    return pending
}

export function nexusMembership(): Promise<Membership> {
    return account().then((answer) => answer.membership)
}

/** Forgets the answer when a session starts or ends, since it can be another account. */
export function resetNexusMembership(): void {
    session++
    pending = null
    publish(null)
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener)
    return () => listeners.delete(listener)
}

/** Null until a lookup for this session settles. */
export function useNexusMembership(): Membership | null {
    return useSyncExternalStore(subscribe, () => known?.membership ?? null)
}

/** Null until a lookup for this session settles, and after one that failed. */
export function useNexusProfile(): NexusProfile | null {
    return useSyncExternalStore(subscribe, () => known?.profile ?? null)
}

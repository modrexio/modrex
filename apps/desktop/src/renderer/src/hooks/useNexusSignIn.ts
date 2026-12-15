import { useSyncExternalStore } from 'react'
import { api } from '../api'
import { describeNexusError } from '../nexusErrors'

export type NexusSignInStatus = 'idle' | 'awaiting' | 'finishing' | 'interrupted'

let snapshot: { status: NexusSignInStatus; error: string | null } = {
    status: 'idle',
    error: null,
}
const listeners = new Set<() => void>()
let stopListening: (() => void) | undefined
let focusTimer: ReturnType<typeof setTimeout> | undefined
// The newest click's start call. A failure sent while it is on its way to the backend
// belongs to an attempt that click replaces, and once the backend has the new attempt it
// drops failures of older ones itself. Older clicks still pending say nothing about the
// attempt the user is now waiting on, so neither their wait nor their failure counts.
let latestStart = 0
let latestStarting = false

function update(status: NexusSignInStatus, error: string | null = null) {
    clearTimeout(focusTimer)
    snapshot = { status, error }
    for (const listener of listeners) listener()
}

function onFocus() {
    if (snapshot.status !== 'awaiting') return
    clearTimeout(focusTimer)
    // The single instance plugin in lib.rs also focuses a successful handoff.
    // Allow its callback to arrive before treating the return as interrupted.
    focusTimer = setTimeout(() => {
        if (snapshot.status === 'awaiting') update('interrupted')
    }, 2000)
}

function subscribe(listener: () => void) {
    if (!stopListening) {
        const offCallbackReceived = api.onNexusOAuthCallbackReceived(() => {
            update('finishing', snapshot.error)
        })
        const offFailed = api.onNexusOAuthFailed((message) => {
            if (!latestStarting) update('idle', describeNexusError(message))
        })
        const offSignedIn = api.onNexusOAuthSignedIn(() => update('idle'))
        window.addEventListener('focus', onFocus)
        stopListening = () => {
            offCallbackReceived()
            offFailed()
            offSignedIn()
            window.removeEventListener('focus', onFocus)
        }
    }
    listeners.add(listener)
    return () => {
        listeners.delete(listener)
    }
}

function getSnapshot() {
    return snapshot
}

async function signIn() {
    const start = ++latestStart
    update('awaiting')
    latestStarting = true
    try {
        await api.nexusOAuthStart()
    } catch (error) {
        if (start === latestStart) update('idle', describeNexusError(error))
    } finally {
        if (start === latestStart) latestStarting = false
    }
}

// Test support for isolating the shared state and subscriptions between cases.
export function resetNexusSignInForTests() {
    stopListening?.()
    stopListening = undefined
    update('idle')
}

export function useNexusSignIn() {
    const { status, error } = useSyncExternalStore(subscribe, getSnapshot)
    return { status, error, signIn }
}

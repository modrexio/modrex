import { useSyncExternalStore } from 'react'

// A Nexus handoff problem that belongs to no install row: an nxm link Modrex could not
// route to a game and mod, a failure for a download no row started, or a browser wait
// that ran out. Without this the user clicked Mod Manager Download and saw nothing.
let problem: string | null = null
const listeners = new Set<() => void>()

function publish(next: string | null) {
    problem = next
    listeners.forEach((listener) => listener())
}

export function reportNexusHandoffProblem(message: string): void {
    publish(message)
}

export function dismissNexusHandoffProblem(): void {
    publish(null)
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener)
    return () => listeners.delete(listener)
}

export function useNexusHandoffProblem(): string | null {
    return useSyncExternalStore(subscribe, () => problem)
}

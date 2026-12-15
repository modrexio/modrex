import { useEffect, useRef } from 'react'
import type { GameId, InstalledMod } from '../../../shared/types'
import { hasCatalogLink } from './installedUtils'
import { hasSource } from '../sources'
import { waitForForegroundClear } from '../requestPriority'
import { useNexusAuthEpoch } from '../nexusModCache'
import { api } from '../api'

const STAGGER_MS = 2000

interface Options {
    installed: InstalledMod[]
    gamePath: string | null
    activeGame: GameId
    onRefreshInstalled: () => Promise<void>
}

// Background counterpart to useModActions' manual "Identify" action: the first time a
// mod appears unidentified, try Nexus's content index once, automatically. Never
// re-attempts a mod that already has an outcome recorded (a real identity, or
// nexusContentMissed) - this only ever covers a mod's first appearance, same
// precondition identify_mod_via_nexus_content itself enforces server-side. Staggered and
// yielding to foreground activity so it never competes with the user's own browsing or
// install actions on the shared rate-limited Nexus connection.
export function useAutoIdentifyNexusMods({
    installed,
    gamePath,
    activeGame,
    onRefreshInstalled,
}: Options): void {
    const attempted = useRef<Set<string>>(new Set())
    // Each identification refreshes the installed list, which replaces this effect while
    // its pass is still running. The newer pass waits for the older one to finish its
    // current mod, then carries on from the fresh list, so passes never overlap on the
    // rate-limited connection and a refresh never ends the pass.
    const previousPass = useRef<Promise<void>>(Promise.resolve())
    const nexusAuthEpoch = useNexusAuthEpoch()

    // A mod is attempted once per game, and once per Nexus session: an attempt that only
    // failed because the token was dead is not an answer, and without the reset it would
    // never be asked again for the rest of the session.
    useEffect(() => {
        attempted.current = new Set()
    }, [activeGame, nexusAuthEpoch])

    useEffect(() => {
        if (!gamePath || !hasSource(activeGame, 'nexus')) return
        const candidates = installed.filter(
            (m) =>
                !m.deployment &&
                !hasCatalogLink(m) &&
                m.nexusContentMissed !== true &&
                !m.missing &&
                !attempted.current.has(m.uid)
        )
        if (candidates.length === 0) return

        let cancelled = false

        const pass = previousPass.current.then(async () => {
            for (const mod of candidates) {
                if (cancelled) break
                if (attempted.current.has(mod.uid)) continue
                await waitForForegroundClear()
                if (cancelled) break
                // Asked before every mod, since the user can sign out mid-pass. Signed out,
                // each attempt would only fail with "sign in required". Signing in bumps the
                // auth epoch, which runs this effect again. A failed check ends only this
                // pass, because a rejected pass would end every pass chained after it.
                const signedIn = await api.isNexusSignedIn().catch((e: unknown) => {
                    console.error('Background Nexus identification could not check sign-in', e)
                    return false
                })
                if (cancelled || !signedIn) break
                attempted.current.add(mod.uid)
                try {
                    await api.identifyModViaNexusContent(mod.uid, gamePath, activeGame)
                    await onRefreshInstalled()
                } catch (e) {
                    // Best-effort: a background pass must not interrupt the user with a
                    // failure toast for a mod they never asked about. The manual Identify
                    // button still surfaces a real error on request.
                    console.error(`Background Nexus identification failed for ${mod.uid}`, e)
                }
                await new Promise((resolve) => setTimeout(resolve, STAGGER_MS))
            }
        })
        previousPass.current = pass

        return () => {
            cancelled = true
        }
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [installed, gamePath, activeGame, nexusAuthEpoch])
}

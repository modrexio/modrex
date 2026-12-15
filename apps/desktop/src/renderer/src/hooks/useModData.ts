import { warn } from '@tauri-apps/plugin-log'
import { useState, useEffect } from 'react'
import type { ModSummary, InstalledMod, GameId } from '../../../shared/types'
import { getInstalledMetaEntry, fetchInstalledModsMeta, INSTALLED_META_TTL_MS } from '../modCache'
import {
    getNexusInstalledMetaEntry,
    fetchInstalledNexusModsMeta,
    useNexusAuthEpoch,
} from '../nexusModCache'
import { useModVersions } from './useModVersions'
import type { VersionState } from '../modVersions'
import { nexusFileId, nexusReplacement, updatableMods } from '../updatePolicy'
import type { NexusFileCheck } from '../api'
import { getLocalImage } from '../thumbnailCache'
import { workshopMetadataId } from './installedUtils'

interface NexusObservation {
    state: VersionState
    checkedAt: number
    files: NexusFileCheck[]
    // The installed files it was made for. Until the effect replaces it, a mounted hook
    // still holds the observation of files that have since changed on disk.
    fileSet: string
}

// Every installed file of each Nexus mod, in a stable order. The records of one mod share
// an id, and the installed list can change order without changing what is installed.
function nexusFileSets(installed: InstalledMod[]): Map<number, string> {
    const files = new Map<number, number[]>()
    for (const mod of installed) {
        if (mod.source !== 'nexus') continue
        const ids = files.get(mod.id) ?? []
        ids.push(nexusFileId(mod) ?? 0)
        files.set(mod.id, ids)
    }
    return new Map([...files].map(([id, ids]) => [id, ids.sort((a, b) => a - b).join(',')]))
}

function readInstalledMeta(installed: InstalledMod[], gameId: GameId) {
    const fileSets = nexusFileSets(installed)
    const attempted = new Map<number, number>()
    const initial = new Map<number, ModSummary>()
    const initialNexusVersions = new Map<number, NexusObservation>()
    const unchecked = new Set<number>()
    for (const mod of installed) {
        const nexusEntry =
            mod.source === 'nexus'
                ? getNexusInstalledMetaEntry(gameId, Number(mod.remoteId))
                : undefined
        const workshopEntry =
            !mod.source || mod.source === 'modworkshop'
                ? getInstalledMetaEntry(Number(mod.remoteId))
                : undefined
        const entry = nexusEntry ?? workshopEntry
        if (!entry) continue
        initial.set(mod.id, entry.mod)
        if (
            !initialNexusVersions.has(mod.id) &&
            !unchecked.has(mod.id) &&
            Date.now() - entry.fetchedAt < INSTALLED_META_TTL_MS
        ) {
            attempted.set(mod.id, entry.fetchedAt)
        }
        if (nexusEntry) {
            const id = nexusFileId(mod)
            // A file the cached checks do not cover waits for its own check. Compared with
            // the page version alone, a current optional file would read as outdated.
            if (id !== undefined && !nexusEntry.files.some((file) => file.fileId === id)) {
                attempted.delete(mod.id)
                unchecked.add(mod.id)
                initialNexusVersions.delete(mod.id)
                continue
            }
            if (unchecked.has(mod.id)) continue
            const state: VersionState =
                nexusEntry.mod.version === ''
                    ? { status: 'unversioned' }
                    : { status: 'known', version: nexusEntry.mod.version }
            initialNexusVersions.set(mod.id, {
                state,
                checkedAt: nexusEntry.fetchedAt,
                files: nexusEntry.files,
                fileSet: fileSets.get(mod.id)!,
            })
        }
    }
    return { initial, initialNexusVersions, attempted, fileSets }
}

export function useModData(
    installed: InstalledMod[],
    workshopId: number | undefined,
    gameId: GameId
) {
    const [modData, setModData] = useState(() => readInstalledMeta(installed, gameId).initial)
    const [failedIds, setFailedIds] = useState(new Set<number>())
    const [nexusVersions, setNexusVersions] = useState(
        () => readInstalledMeta(installed, gameId).initialNexusVersions
    )
    const [clock, setClock] = useState(0)
    const nexusAuthEpoch = useNexusAuthEpoch()
    const workshop = installed.filter((mod) => workshopMetadataId(mod) !== undefined)
    const remoteVersions = useModVersions(workshop.map((mod) => Number(mod.remoteId)))
    const key = installed
        .map((mod) =>
            [
                mod.id,
                mod.source,
                mod.remoteId,
                mod.source === 'nexus' ? nexusFileId(mod) : undefined,
            ].join(':')
        )
        .sort()
        .join(',')

    useEffect(() => {
        let cancelled = false
        let running = false
        const { initial, initialNexusVersions, attempted, fileSets } = readInstalledMeta(
            installed,
            gameId
        )
        for (const mod of initial.values()) {
            if (mod.thumbnail?.file)
                void getLocalImage(mod.thumbnail.file, 'card').catch((error) => {
                    void warn(`Card thumbnail prefetch failed: ${String(error)}`)
                })
        }
        setModData(initial)
        setFailedIds(new Set())
        setNexusVersions(initialNexusVersions)

        function accept(
            source: 'nexus' | 'modworkshop',
            remoteId: number,
            mod: ModSummary | null,
            version?: string,
            files: NexusFileCheck[] = []
        ) {
            if (cancelled) return
            for (const ins of installed) {
                if ((ins.source ?? 'modworkshop') !== source || Number(ins.remoteId) !== remoteId)
                    continue
                attempted.set(ins.id, Date.now())
                setFailedIds((previous) => {
                    const next = new Set(previous)
                    if (mod) next.delete(ins.id)
                    else next.add(ins.id)
                    return next
                })
                if (mod) {
                    setModData((previous) => new Map(previous).set(ins.id, mod))
                    if (mod.thumbnail?.file)
                        void getLocalImage(mod.thumbnail.file, 'card').catch((error) => {
                            void warn(`Card thumbnail prefetch failed: ${String(error)}`)
                        })
                }
                if (source === 'nexus') {
                    const state: VersionState =
                        version === undefined
                            ? { status: 'failed', error: 'Nexus metadata unavailable' }
                            : version === ''
                              ? { status: 'unversioned' }
                              : { status: 'known', version }
                    setNexusVersions((previous) =>
                        new Map(previous).set(ins.id, {
                            state,
                            checkedAt: Date.now(),
                            files,
                            fileSet: fileSets.get(ins.id)!,
                        })
                    )
                }
            }
        }

        async function refresh() {
            if (running) return
            running = true
            setClock(Date.now())
            try {
                const workshopIds: number[] = []
                const nexusFiles = new Map<number, number[]>()
                for (const mod of installed) {
                    const id = Number(mod.remoteId)
                    if (!Number.isInteger(id) || id <= 0) continue
                    if (Date.now() - (attempted.get(mod.id) ?? -Infinity) < INSTALLED_META_TTL_MS)
                        continue
                    if (mod.source === 'nexus') {
                        const files = nexusFiles.get(id) ?? []
                        const fileId = nexusFileId(mod)
                        if (fileId !== undefined && !files.includes(fileId)) files.push(fileId)
                        nexusFiles.set(id, files)
                    } else if (workshopMetadataId(mod) !== undefined) workshopIds.push(id)
                }
                await Promise.all([
                    workshopId === undefined || !workshopIds.length
                        ? Promise.resolve()
                        : fetchInstalledModsMeta(workshopId, workshopIds).then(
                              ({ mods, failedIds }) => {
                                  for (const [id, mod] of mods) accept('modworkshop', id, mod)
                                  for (const id of failedIds) accept('modworkshop', id, null)
                              }
                          ),
                    !nexusFiles.size
                        ? Promise.resolve()
                        : fetchInstalledNexusModsMeta(
                              gameId,
                              nexusFiles,
                              (id, mod, files) => accept('nexus', id, mod, mod?.version, files),
                              () => cancelled
                          ),
                ])
            } finally {
                running = false
            }
        }
        void refresh()
        const timer = setInterval(() => void refresh(), 30_000)
        const focus = () => void refresh()
        window.addEventListener('focus', focus)
        return () => {
            cancelled = true
            clearInterval(timer)
            window.removeEventListener('focus', focus)
        }
        // Identity changes restart ownership; version/enabled changes do not.
        // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [key, workshopId, gameId, nexusAuthEpoch])

    const versions = new Map<number, VersionState>()
    for (const mod of workshop)
        versions.set(mod.id, remoteVersions.get(Number(mod.remoteId)) ?? { status: 'pending' })
    const currentFileSets = nexusFileSets(installed)
    const observations = [...nexusVersions].filter(
        ([id, entry]) => entry.fileSet === currentFileSets.get(id)
    )
    for (const [id, entry] of observations) {
        const state = entry.state
        versions.set(
            id,
            clock - entry.checkedAt >= INSTALLED_META_TTL_MS &&
                (state.status === 'known' || state.status === 'unversioned')
                ? { status: 'stale', previous: state }
                : state
        )
    }
    const nexusFiles = new Map<number, NexusFileCheck[]>()
    for (const [id, entry] of observations) {
        if (entry.files.length) nexusFiles.set(id, entry.files)
    }
    const updatable = updatableMods(installed, versions, modData, nexusFiles)
    const updateVersions = new Map<number, string>()
    // The exact Nexus file each update installs, known only from a replacement chain.
    const nexusUpdateFiles = new Map<number, number>()
    for (const mod of updatable) {
        const state = versions.get(mod.id)
        const replacement = nexusReplacement(mod, nexusFiles.get(mod.id))
        if (replacement) nexusUpdateFiles.set(mod.id, replacement.fileId)
        // The page version describes the mod's main file, which a replaced optional file
        // may not be, so the replacement's own version wins when it has one.
        const version = replacement?.version || (state?.status === 'known' ? state.version : '')
        if (version) updateVersions.set(mod.id, version)
    }
    return { modData, failedIds, versions, updateVersions, nexusUpdateFiles, updatable }
}

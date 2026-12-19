import { ScrollArea } from './ScrollArea'
import { useState, useEffect, useMemo, useRef } from 'react'
import { TITLE_ROW_MIN_H } from './pageHeader'
import { nativeIdFor } from '../sources'
import { Search, ArrowDownUp, CloudOff, SearchX } from 'lucide-react'
import type { GameId, InstalledMod, ModSummary, ModTag, Paginated } from '../../../shared/types'
import { GAMES } from '../../../shared/types'
import { SearchClearButton } from './ui/SearchClearButton'
import { EmptyState } from './ui/EmptyState'
import { useIncludeAdultMods } from '../nexusAdultContent'
import { NexusSignInPrompt } from './NexusSignInPrompt'
import { SkeletonCard } from './SkeletonCard'
import { ModCard } from './ModCard'
import { Select } from './Select'
import { TagFilter } from './TagFilter'
import { SourceSelect } from './SourceSelect'
import { PaginationFooter } from './PaginationFooter'
import { t } from '../i18n'
import { describeNexusError } from '../nexusErrors'
import { api } from '../api'
import {
    useModInstall,
    useSourceInstallError,
    isInstallBusy,
    installProgress,
    installLabel,
} from '../installState'

interface Props {
    activeGame: GameId
    isActive: boolean
    source: string
    onSourceChange: (next: string) => void
    gamePath: string | null
    installed: InstalledMod[]
    onRefreshInstalled: () => Promise<void>
    onOpenDetail: (modId: number, initialMod?: ModSummary) => void
}

function NexusGridCard({
    activeGame,
    mod,
    installed,
    busy,
    gamePath,
    domain,
    onOpenDetail,
    onUninstall,
    onEnable,
    onDisable,
    onError,
}: {
    activeGame: GameId
    mod: ModSummary
    installed: InstalledMod | undefined
    busy: boolean
    gamePath: string | null
    domain: string
    onOpenDetail: Props['onOpenDetail']
    onUninstall: (mod: InstalledMod) => void
    onEnable: (mod: InstalledMod) => void
    onDisable: (mod: InstalledMod) => void
    onError: (error: string) => void
}) {
    const operation = useModInstall(activeGame, 'nexus', mod.id)
    return (
        <ModCard
            mod={mod}
            installed={installed}
            showMeta
            onOpen={() => onOpenDetail(mod.id, mod)}
            onInstall={() => {
                void api
                    .requestNexusDownload(
                        activeGame,
                        mod.id,
                        `https://www.nexusmods.com/${domain}/mods/${mod.id}?tab=files`
                    )
                    .catch((error) => onError(describeNexusError(error)))
            }}
            onUninstall={() => installed && onUninstall(installed)}
            onEnable={() => installed && onEnable(installed)}
            onDisable={() => installed && onDisable(installed)}
            loading={busy || isInstallBusy(operation)}
            progress={installProgress(operation)}
            loadingLabel={isInstallBusy(operation) ? installLabel(operation) : undefined}
            gamePath={gamePath}
        />
    )
}

// Must match PAGE_SIZE in nexus.rs, which pages by offset rather than page number.
// Only the offset calculation needs it now; last_page comes back in the response meta.
const PAGE_SIZE = 24

const SORT_VALUES = ['updatedAt', 'downloads', 'endorsements', 'relevance']

// Nexus filters search by tag name, while TagFilter tracks the ids it lists.
function tagNames(tags: ModTag[], ids: number[]): string[] {
    return ids.map((id) => {
        const tag = tags.find((candidate) => candidate.id === id)
        if (!tag) throw new Error(`Nexus tag ${id} is not in the loaded tag list`)
        return tag.name
    })
}

function getSavedSort(game: GameId): string {
    const saved = localStorage.getItem(`modrex:${GAMES[game].storageKey}:nexus-sort`)
    return SORT_VALUES.includes(saved as string) ? (saved as string) : 'updatedAt'
}

export function NexusBrowsePage(props: Props) {
    const includeAdult = useIncludeAdultMods()
    return <NexusResults key={String(includeAdult)} {...props} includeAdult={includeAdult} />
}

function NexusResults({
    includeAdult,
    activeGame,
    isActive,
    source,
    onSourceChange,
    gamePath,
    installed,
    onRefreshInstalled,
    onOpenDetail,
}: Props & { includeAdult: boolean }) {
    const domain = nativeIdFor(activeGame, 'nexus')
    const [page, setPage] = useState(1)
    const [query, setQuery] = useState('')
    const [sort, setSort] = useState(() => getSavedSort(activeGame))
    const [tags, setTags] = useState<ModTag[]>([])
    const [tagError, setTagError] = useState<string | null>(null)
    const [includeTags, setIncludeTags] = useState<number[]>([])
    const [excludeTags, setExcludeTags] = useState<number[]>([])
    const [result, setResult] = useState<Paginated<ModSummary> | null>(null)
    const [loading, setLoading] = useState(true)
    const [error, setError] = useState<string | null>(null)
    const [signedIn, setSignedIn] = useState<boolean | null>(null)
    const [sessionExpired, setSessionExpired] = useState(false)
    const [busyUid, setBusyUid] = useState<string | null>(null)
    const installError = useSourceInstallError(activeGame, 'nexus')
    const visibleError =
        error ??
        installError ??
        (tagError ? t('browse.filterLoadFailed', { error: tagError }) : null)
    const debounceRef = useRef<ReturnType<typeof setTimeout> | null>(null)
    const fetchIdRef = useRef(0)
    const lastFetchedRef = useRef('')
    const tagsRequestedRef = useRef(false)
    const scrollRef = useRef<HTMLDivElement>(null)

    const sortOptions = useMemo(
        () => [
            { value: 'updatedAt', label: t('nexus.sort.lastUpdated') },
            { value: 'downloads', label: t('nexus.sort.mostDownloaded') },
            { value: 'endorsements', label: t('nexus.sort.mostEndorsed') },
            { value: 'relevance', label: t('nexus.sort.relevance') },
        ],
        []
    )

    // Nexus installs carry their nexus mod id in remoteId.
    const installedByNexusId = useMemo(() => {
        const map = new Map<number, InstalledMod>()
        for (const m of installed) {
            if (m.source === 'nexus' && m.remoteId) map.set(Number(m.remoteId), m)
        }
        return map
    }, [installed])

    async function runModAction(ins: InstalledMod, action: () => Promise<void>) {
        if (!gamePath) return
        setBusyUid(ins.uid)
        setError(null)
        try {
            await action()
            await onRefreshInstalled()
        } catch (e) {
            setError(describeNexusError(e))
        } finally {
            setBusyUid(null)
        }
    }

    function handleUninstall(ins: InstalledMod) {
        void runModAction(ins, () => api.uninstallMod(ins.uid, gamePath!, activeGame))
    }

    function handleEnable(ins: InstalledMod) {
        void runModAction(ins, () => api.enableMod(ins.uid, gamePath!, activeGame))
    }

    function handleDisable(ins: InstalledMod) {
        void runModAction(ins, () => api.disableMod(ins.uid, gamePath!, activeGame))
    }

    // Re-check on activation because sign-in and sign-out happen in Settings while
    // this page remains mounted in a hidden pane.
    useEffect(() => {
        if (!isActive) return
        let cancelled = false
        void api.isNexusSignedIn().then((isSignedIn) => {
            if (!cancelled) setSignedIn(isSignedIn)
        })
        return () => {
            cancelled = true
        }
    }, [isActive])

    // A session that lapses while this page is open would otherwise leave the grid
    // reporting whatever the failed request said, which reads as Nexus being broken
    // rather than as a sign-in the user has to redo.
    useEffect(() => {
        const offExpired = api.onNexusSessionExpired(() => {
            setSignedIn(false)
            setSessionExpired(true)
            setError(null)
        })
        const offSignedOut = api.onNexusSignedOut(() => {
            setSignedIn(false)
            setSessionExpired(false)
            setError(null)
        })
        const offSignedIn = api.onNexusOAuthSignedIn(() => {
            setSignedIn(true)
            setSessionExpired(false)
            setError(null)
            // The failed attempt is still the last one recorded, so clear it or the fetch
            // effect below treats the page as already loaded for these filters.
            lastFetchedRef.current = ''
        })
        return () => {
            offExpired()
            offSignedOut()
            offSignedIn()
        }
    }, [])

    // Requested once per mount, and again only after a failure. The page remounts when
    // the game or the adult content setting changes, and both change which tags Nexus
    // lists. A request still running when the page is hidden still lands.
    useEffect(() => {
        if (!isActive || signedIn !== true || tagsRequestedRef.current) return
        tagsRequestedRef.current = true
        setTagError(null)
        api.nexusListTags(activeGame, includeAdult)
            .then(setTags)
            .catch((e) => {
                tagsRequestedRef.current = false
                setTagError(describeNexusError(e))
            })
        // eslint-disable-next-line react-hooks/exhaustive-deps -- activeGame and includeAdult are stable per mount
    }, [isActive, signedIn])

    useEffect(() => {
        if (!isActive || signedIn !== true || !domain) return
        const filters = JSON.stringify([page, query, sort, includeTags, excludeTags])
        // Successful results stay valid across tab switches; only param changes
        // or a prior failure warrant hitting the rate-limited API again.
        if (filters === lastFetchedRef.current && result !== null && !error) return
        if (filters !== lastFetchedRef.current) {
            if (scrollRef.current) scrollRef.current.scrollTop = 0
            setResult(null)
            setLoading(true)
        } else if (error) {
            setLoading(true)
        }
        if (debounceRef.current) clearTimeout(debounceRef.current)
        // Taken before the debounce, so a request already in flight for the previous
        // filters can no longer land while this one waits.
        const id = ++fetchIdRef.current
        debounceRef.current = setTimeout(
            async () => {
                lastFetchedRef.current = filters
                setError(null)
                try {
                    const data = await api.nexusSearchMods(
                        activeGame,
                        query,
                        sort,
                        (page - 1) * PAGE_SIZE,
                        includeAdult,
                        tagNames(tags, includeTags),
                        tagNames(tags, excludeTags)
                    )
                    if (fetchIdRef.current !== id) return
                    setResult(data)
                    setLoading(false)
                } catch (e) {
                    if (fetchIdRef.current !== id) return
                    setError(describeNexusError(e))
                    setLoading(false)
                }
            },
            query ? 400 : 0
        )
        return () => {
            if (debounceRef.current) clearTimeout(debounceRef.current)
        }
        // eslint-disable-next-line react-hooks/exhaustive-deps -- result/error are fetch outputs, not fetch inputs; domain/activeGame are stable per mount via key={activeGame}
    }, [isActive, signedIn, page, query, sort, includeAdult, includeTags, excludeTags])

    function handleQueryChange(val: string) {
        setQuery(val)
        setPage(1)
    }

    function handleTagsChange(include: number[], exclude: number[]) {
        setIncludeTags(include)
        setExcludeTags(exclude)
        setPage(1)
    }

    function handleSortChange(val: string) {
        localStorage.setItem(`modrex:${GAMES[activeGame].storageKey}:nexus-sort`, val)
        setSort(val)
        setPage(1)
    }

    if (!domain) return null

    return (
        <div className="h-full flex flex-col">
            <div className="px-6 py-4 border-b border-border shrink-0 flex flex-col gap-3">
                <div className={`flex items-center justify-between gap-3 ${TITLE_ROW_MIN_H}`}>
                    <div className="flex items-center gap-3 min-w-0">
                        <h1 className="text-lg font-semibold shrink-0">{t('browse.title')}</h1>
                        <SourceSelect
                            activeGame={activeGame}
                            value={source}
                            onChange={onSourceChange}
                        />
                    </div>
                </div>
                <div className="flex gap-2">
                    <div className="relative flex-1">
                        <Search className="absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-text-subtle pointer-events-none" />
                        <input
                            type="text"
                            placeholder={t('nexus.searchPlaceholder')}
                            value={query}
                            disabled={signedIn !== true}
                            onChange={(e) => handleQueryChange(e.target.value)}
                            className={`w-full text-sm pl-8 py-1.5 rounded bg-surface-hover border border-border text-text placeholder:text-text-subtle focus:outline-none focus:border-accent transition-colors ${query ? 'pr-7' : 'pr-3'}`}
                        />
                        {query && <SearchClearButton onClick={() => handleQueryChange('')} />}
                    </div>
                    {signedIn === true && tags.length > 0 && (
                        <TagFilter
                            tags={tags}
                            include={includeTags}
                            exclude={excludeTags}
                            onChange={handleTagsChange}
                        />
                    )}
                    <Select
                        value={sort}
                        disabled={signedIn !== true}
                        onChange={handleSortChange}
                        options={sortOptions}
                        icon={<ArrowDownUp className="w-3.5 h-3.5 text-text-subtle" />}
                    />
                </div>
            </div>

            {/* Suppressed while signed out, because the prompt below already explains the
                situation in the user's terms. A request in flight when the session ends
                rejects after the expiry event has been handled, so its raw message would
                otherwise land on top of that prompt. */}
            {visibleError && signedIn !== false && (
                <div className="mx-6 mt-4 px-4 py-3 bg-danger/30 border border-danger-hover rounded text-sm text-danger-text">
                    {visibleError}
                </div>
            )}

            {signedIn === false ? (
                <NexusSignInPrompt sessionExpired={sessionExpired} />
            ) : (
                <ScrollArea
                    hostClassName="flex-1"
                    ref={scrollRef}
                    className="overflow-y-auto px-6 py-4"
                >
                    {loading ? (
                        <div className="grid grid-cols-2 gap-4 xl:grid-cols-3 2xl:grid-cols-4">
                            {Array.from({ length: 24 }, (_, i) => (
                                <SkeletonCard key={i} />
                            ))}
                        </div>
                    ) : !result ? (
                        <EmptyState icon={CloudOff}>{t('nexus.loadFailed')}</EmptyState>
                    ) : result.data.length === 0 ? (
                        <EmptyState icon={SearchX}>{t('nexus.noMods')}</EmptyState>
                    ) : (
                        <div className="grid grid-cols-2 gap-4 xl:grid-cols-3 2xl:grid-cols-4">
                            {result.data.map((mod) => {
                                const ins = installedByNexusId.get(mod.id)
                                return (
                                    <NexusGridCard
                                        key={mod.id}
                                        activeGame={activeGame}
                                        mod={mod}
                                        installed={ins}
                                        domain={domain}
                                        onOpenDetail={onOpenDetail}
                                        onUninstall={handleUninstall}
                                        onEnable={handleEnable}
                                        onDisable={handleDisable}
                                        onError={setError}
                                        busy={ins?.uid === busyUid}
                                        gamePath={gamePath}
                                    />
                                )
                            })}
                        </div>
                    )}
                </ScrollArea>
            )}

            {signedIn === true && (
                <PaginationFooter
                    page={page}
                    lastPage={result?.meta.last_page ?? null}
                    label={result && t('nexus.modCount', { total: result.meta.total })}
                    onPageChange={setPage}
                />
            )}
        </div>
    )
}

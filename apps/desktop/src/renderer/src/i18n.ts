import { useSyncExternalStore } from 'react'
import { error as logError } from '@tauri-apps/plugin-log'
import { parseSourceValue, parseTargetValue, resolveTargetValue } from '@shulha/lexmit/runtime'
import en from './i18n/en.json'
import { LOCALE_IDS, isLocaleId, loadLocaleBundle, matchLocale, type LocaleId } from './locales'

type DotPaths<T> = T extends string
    ? never
    : {
          [K in keyof T & string]: T[K] extends string
              ? K
              : T[K] extends object
                ? `${K}.${DotPaths<T[K]>}`
                : never
      }[keyof T & string]

export type StringKey = DotPaths<typeof en>

const LOCALE_STORAGE_KEY = 'modrex:locale'

function detectLocale(): LocaleId {
    if (typeof localStorage === 'undefined') return 'en'

    const saved = localStorage.getItem(LOCALE_STORAGE_KEY)
    if (isLocaleId(saved)) return saved

    if (typeof navigator === 'undefined') return 'en'

    for (const lang of navigator.languages ?? [navigator.language]) {
        const locale = matchLocale(lang, LOCALE_IDS)
        if (locale) return locale
    }

    return 'en'
}

let activeLocale: LocaleId = 'en'
let activeBundle: Record<string, unknown> | undefined
let localeRequest = 0
const listeners = new Set<() => void>()

function reportLocaleLoadError(id: LocaleId, error: unknown) {
    void logError(`Failed to load locale ${id}: ${String(error)}`)
}

export function initializeLocale(): Promise<void> | undefined {
    const id = detectLocale()
    return loadLocaleBundle(id)?.then(
        (bundle) => {
            activeLocale = id
            activeBundle = bundle
        },
        (error) => reportLocaleLoadError(id, error)
    )
}

export function getLocale(): LocaleId {
    return activeLocale
}

export async function setLocale(id: LocaleId): Promise<void> {
    const request = ++localeRequest
    if (id === activeLocale) return

    let bundle: Record<string, unknown> | undefined
    try {
        const loading = loadLocaleBundle(id)
        bundle = loading ? await loading : undefined
    } catch (error) {
        reportLocaleLoadError(id, error)
        return
    }
    if (request !== localeRequest) return

    activeBundle = bundle
    activeLocale = id
    if (typeof localStorage !== 'undefined') localStorage.setItem(LOCALE_STORAGE_KEY, id)
    for (const listener of listeners) listener()
}

export function subscribeLocale(callback: () => void): () => void {
    listeners.add(callback)
    return () => listeners.delete(callback)
}

export function useLocale(): LocaleId {
    return useSyncExternalStore(subscribeLocale, getLocale)
}

export { LOCALE_IDS }

function bundleValue(bundle: unknown, parts: readonly string[]): string | undefined {
    let value = bundle
    for (const part of parts) {
        if (typeof value !== 'object' || value === null) return undefined
        value = (value as Record<string, unknown>)[part]
    }
    return typeof value === 'string' ? value : undefined
}

function get(key: StringKey): string {
    const parts = (key as string).split('.')
    const sourceText = bundleValue(en, parts)
    if (sourceText === undefined) return key
    if (activeLocale === 'en') return sourceText

    const storedTarget = bundleValue(activeBundle, parts)
    return resolveTargetValue(parseSourceValue(sourceText), parseTargetValue(storedTarget))
}

export function t(key: StringKey, vars?: Record<string, string | number>): string {
    const value = get(key)
    if (!vars) return value
    return value.replace(/\{(\w+)\}/g, (_, k) => String(vars[k] ?? `{${k}}`))
}

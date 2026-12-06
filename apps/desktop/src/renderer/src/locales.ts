import { localeNativeName } from '@shulha/lexmit/runtime'

export type LocaleId = string

// Locales are discovered from the files in i18n/, so adding a language is one new JSON file.
// Only English, the fallback, is bundled eagerly, which i18n.test.ts checks.
const modules = import.meta.glob<Record<string, unknown>>(['./i18n/*.json', '!./i18n/en.json'], {
    import: 'default',
})

function idFromPath(path: string): LocaleId {
    const match = path.match(/\/i18n\/(.+)\.json$/)
    if (!match) throw new Error(`Unexpected locale file path: ${path}`)
    return match[1]!
}

const bundleLoaders = new Map(
    Object.entries(modules).map(([path, load]) => [idFromPath(path), load])
)

export const LOCALE_IDS: LocaleId[] = [
    'en',
    ...[...bundleLoaders.keys()].sort((a, b) => a.localeCompare(b)),
]

export function loadLocaleBundle(id: LocaleId): Promise<Record<string, unknown>> | undefined {
    return bundleLoaders.get(id)?.()
}

export function isLocaleId(value: string | null): value is LocaleId {
    return value !== null && LOCALE_IDS.includes(value)
}

export function matchLocale(value: string, available: readonly LocaleId[]): LocaleId | null {
    let candidate: string
    try {
        candidate = Intl.getCanonicalLocales(value)[0]!
    } catch {
        return null
    }

    while (candidate) {
        if (available.includes(candidate)) return candidate

        const separator = candidate.lastIndexOf('-')
        if (separator === -1) return null
        candidate = candidate.slice(0, separator)

        const trailingSubtag = candidate.slice(candidate.lastIndexOf('-') + 1)
        if (trailingSubtag.length === 1) {
            candidate = candidate.slice(0, candidate.lastIndexOf('-'))
        }
    }

    return null
}

export function localeLabel(id: LocaleId): string {
    return `${id.toUpperCase()}  ${localeNativeName(id)}`
}

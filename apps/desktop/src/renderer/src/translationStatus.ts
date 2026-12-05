import { parseSourceValue, parseTargetValue, usableTargetText } from '@shulha/lexmit/runtime'

export type TranslationBundle = { [key: string]: string | TranslationBundle }

export function translationCoverage(source: TranslationBundle, target?: TranslationBundle) {
    let translated = 0
    let total = 0

    for (const [key, value] of Object.entries(source)) {
        const targetValue = target?.[key]
        if (typeof value !== 'string') {
            const nested = translationCoverage(value, targetValue as TranslationBundle | undefined)
            translated += nested.translated
            total += nested.total
            continue
        }

        total++
        if (
            usableTargetText(parseSourceValue(value), parseTargetValue(targetValue)) !== undefined
        ) {
            translated++
        }
    }

    return { translated, total }
}

export function sourceTranslationCoverage(source: TranslationBundle) {
    const { total } = translationCoverage(source)
    return { translated: total, total }
}

import { describe, expect, it } from 'vitest'
import { sourceTranslationCoverage, translationCoverage } from './translationStatus'

describe('translationCoverage', () => {
    it('counts only source keys with usable target text', () => {
        const source = {
            common: {
                install: 'Install',
                cancel: 'Cancel',
                by: 'by {name}',
                count: '{count} mods',
                same: 'Modrex',
            },
            missingSection: { title: 'Settings' },
        }
        const target = {
            common: {
                install: 'Installieren',
                cancel: '! Cancel',
                by: '? von {name}',
                count: '{name} Mods',
                same: 'Modrex',
                extra: 'Extra',
            },
        }

        expect(translationCoverage(source, target)).toEqual({ translated: 3, total: 6 })
    })

    it('excludes review text whose placeholders require English fallback', () => {
        expect(translationCoverage({ count: '{count} mods' }, { count: '? {name} Mods' })).toEqual({
            translated: 0,
            total: 1,
        })
    })

    it('keeps English complete when source strings resemble target markers', () => {
        const source = { missing: '! ', pending: '? text' }
        expect(sourceTranslationCoverage(source)).toEqual({ translated: 2, total: 2 })
    })
})

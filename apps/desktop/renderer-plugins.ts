import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import {
    sourceTranslationCoverage,
    translationCoverage,
    type TranslationBundle,
} from './src/renderer/src/translationStatus.ts'

// Resolution and transforms that vite.config.ts and the preview test preload both apply to the
// renderer, so the app build and the tests cannot drift apart.

export const previewDir = resolve(import.meta.dirname, 'src/renderer/preview')
export const bindingsPath = resolve(import.meta.dirname, 'src/shared/bindings.ts')
export const previewBindingsPath = resolve(previewDir, 'bindings.ts')
export const englishLocalePath = resolve(import.meta.dirname, 'src/renderer/src/i18n/en.json')

export const previewShims: Record<string, string> = {
    '@tauri-apps/api/core': resolve(previewDir, 'tauri/core.ts'),
    '@tauri-apps/api/event': resolve(previewDir, 'tauri/event.ts'),
    '@tauri-apps/api/window': resolve(previewDir, 'tauri/window.ts'),
    '@tauri-apps/api/webview': resolve(previewDir, 'tauri/webview.ts'),
    '@tauri-apps/plugin-log': resolve(previewDir, 'tauri/log.ts'),
}

export const translationCoverageQuery = '?translation-coverage'

/** Module source exporting the coverage of one locale file against en.json. */
export function translationCoverageModule(file: string, code: string): string {
    const bundle = JSON.parse(code) as TranslationBundle
    if (resolve(file) === englishLocalePath) {
        return `export default ${JSON.stringify(sourceTranslationCoverage(bundle))}`
    }
    const source = JSON.parse(readFileSync(englishLocalePath, 'utf8')) as TranslationBundle
    return `export default ${JSON.stringify(translationCoverage(source, bundle))}`
}

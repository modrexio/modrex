import { defineConfig, normalizePath } from 'vite'
import react from '@vitejs/plugin-react'
import tailwindcss from '@tailwindcss/vite'
import svgr from 'vite-plugin-svgr'
import { resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import type { Plugin } from 'vite'
import pkg from './package.json' with { type: 'json' }
import {
    bindingsPath,
    englishLocalePath,
    previewBindingsPath,
    previewDir,
    previewShims,
    translationCoverageModule,
    translationCoverageQuery,
} from './renderer-plugins.ts'

const startupIconPath = fileURLToPath(new URL('./assets/icon.png', import.meta.url)).replaceAll(
    '\\',
    '/'
)

const previewRoot = normalizePath(previewDir)
const realBindings = normalizePath(bindingsPath)

function translationCoveragePlugin(): Plugin {
    return {
        name: 'translation-coverage',
        enforce: 'pre',
        transform(code, id) {
            if (!id.endsWith(`.json${translationCoverageQuery}`)) return
            this.addWatchFile(englishLocalePath)
            return translationCoverageModule(id.slice(0, -translationCoverageQuery.length), code)
        },
    }
}

// The preview's own files keep the real bindings, since the mock command table wraps them.
function previewBackend(): Plugin {
    return {
        name: 'preview-backend',
        enforce: 'pre',
        transformIndexHtml: {
            order: 'pre',
            handler(html, context) {
                if (!context.filename.endsWith('index.html')) return html
                return html.replace(
                    '<script type="module"',
                    '<script type="module" src="/preview/boot.ts"></script>\n        <script type="module"'
                )
            },
        },
        async resolveId(source, importer, options) {
            const shim = previewShims[source]
            if (shim) return normalizePath(shim)
            if (importer && normalizePath(importer).startsWith(previewRoot)) return null
            const resolved = await this.resolve(source, importer, { ...options, skipSelf: true })
            if (resolved && normalizePath(resolved.id) === realBindings) {
                return normalizePath(previewBindingsPath)
            }
            return resolved
        },
    }
}

export default defineConfig(({ mode }) => ({
    root: 'src/renderer',
    clearScreen: false,
    server: {
        port: 5173,
        strictPort: true,
    },
    envPrefix: ['VITE_', 'TAURI_ENV_*'],
    define: {
        'import.meta.env.VITE_APP_VERSION': JSON.stringify(pkg.version),
    },
    plugins: [
        ...(mode === 'preview' ? [previewBackend()] : []),
        translationCoveragePlugin(),
        {
            name: 'startup-icon-dev-path',
            transformIndexHtml: {
                order: 'pre',
                handler(html, context) {
                    if (!context.server) return html
                    return html.replace('../../assets/icon.png', `/@fs/${startupIconPath}`)
                },
            },
        },
        svgr(),
        react(),
        tailwindcss(),
    ],
    build: {
        outDir: mode === 'preview' ? '../../out/preview' : '../../out/renderer',
        emptyOutDir: true,
        target: 'chrome105',
        minify: true,
        sourcemap: false,
        rolldownOptions: {
            input: {
                main: resolve(import.meta.dirname, 'src/renderer/index.html'),
                splash: resolve(import.meta.dirname, 'src/renderer/splash.html'),
            },
        },
    },
}))

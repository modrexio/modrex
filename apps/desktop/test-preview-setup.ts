import { plugin } from 'bun'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import pkg from './package.json' with { type: 'json' }
import {
    bindingsPath,
    previewBindingsPath,
    previewDir,
    previewShims,
    translationCoverageModule,
    translationCoverageQuery,
} from './renderer-plugins.ts'

// The preview tests mount the renderer against the browser preview backend, the way the
// preview build in vite.config.ts does.

Object.assign(import.meta.env, {
    DEV: true,
    PROD: false,
    MODE: 'test',
    VITE_APP_VERSION: pkg.version,
})

const withoutQuery = (path: string, query: string, importer: string) =>
    resolve(importer, '..', path.slice(0, -query.length))

plugin({
    name: 'preview-backend',
    setup(build) {
        build.onResolve({ filter: /^@tauri-apps\// }, (args) => {
            const shim = previewShims[args.path]
            if (!shim) return undefined
            return { path: shim }
        })
        // The preview's own files keep the real bindings, since the mock command table wraps them.
        build.onResolve({ filter: /bindings$/ }, (args) => {
            if (args.importer.startsWith(previewDir)) return undefined
            if (resolve(args.importer, '..', `${args.path}.ts`) !== bindingsPath) return undefined
            return { path: previewBindingsPath }
        })
        // The tests never look inside an icon, so an SVG renders as its raw markup.
        build.onResolve({ filter: /\.svg\?react$/ }, (args) => ({
            path: withoutQuery(args.path, '?react', args.importer),
            namespace: 'svg-react',
        }))
        build.onLoad({ filter: /.*/, namespace: 'svg-react' }, (args) => ({
            loader: 'tsx',
            contents: `export default (props: object) => <span {...props} dangerouslySetInnerHTML={{ __html: ${JSON.stringify(readFileSync(args.path, 'utf8'))} }} />`,
        }))
        build.onResolve({ filter: /\.json\?translation-coverage$/ }, (args) => ({
            path: withoutQuery(args.path, translationCoverageQuery, args.importer),
            namespace: 'translation-coverage',
        }))
        build.onLoad({ filter: /.*/, namespace: 'translation-coverage' }, (args) => ({
            loader: 'js',
            contents: translationCoverageModule(args.path, readFileSync(args.path, 'utf8')),
        }))
        build.onLoad({ filter: /\.css$/ }, () => ({ loader: 'js', contents: '' }))
    },
})

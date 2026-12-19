// Hardcoded Tailwind color utilities (e.g. bg-red-500). The project uses only the semantic
// tokens defined in index.css's @theme block (surface, accent, danger and so on). Matches a
// known utility prefix plus color family plus shade, scoped to className attributes below so
// prose and other strings can never false-positive.
const tailwindColor =
    '(bg|text|border|ring|from|to|via|fill|stroke|outline|divide|placeholder|shadow|accent|caret|decoration)-' +
    '(zinc|slate|gray|neutral|stone|red|orange|amber|yellow|lime|green|emerald|teal|cyan|sky|blue|indigo|violet|purple|fuchsia|pink|rose)-' +
    '(50|100|200|300|400|500|600|700|800|900|950)'

function motionClassSelector(pattern: string) {
    return (
        ":matches(JSXAttribute[name.name='className'], CallExpression[callee.name='cva']) " +
        `:matches(Literal[value=/${pattern}/], TemplateElement[value.cooked=/${pattern}/])`
    )
}

// bun lint reads this file in oxlint's config format for the desktop app and the site. The rules
// below match eslint:recommended, typescript-eslint's recommended set and the renderer's
// react-hooks recommended set. The correctness category stays on as well. The parser already
// rejects legacy octal literals, which covers no-octal.
export default {
    plugins: ['eslint', 'typescript'],
    categories: { correctness: 'error' },
    rules: {
        'eslint/no-case-declarations': 'error',
        'eslint/no-empty': 'error',
        'eslint/no-fallthrough': 'error',
        'eslint/no-prototype-builtins': 'error',
        'eslint/no-regex-spaces': 'error',
        'eslint/no-unexpected-multiline': 'error',
        'eslint/no-useless-assignment': 'error',
        'eslint/no-var': 'error',
        'eslint/prefer-const': 'error',
        'eslint/prefer-rest-params': 'error',
        'eslint/prefer-spread': 'error',
        'eslint/preserve-caught-error': 'error',
        'typescript/ban-ts-comment': 'error',
        'typescript/no-array-constructor': 'error',
        'typescript/no-empty-object-type': 'error',
        'typescript/no-explicit-any': 'error',
        'typescript/no-namespace': 'error',
        'typescript/no-require-imports': 'error',
        'typescript/no-unnecessary-type-constraint': 'error',
        'typescript/no-unsafe-function-type': 'error',
        'typescript/no-unused-expressions': 'error',
        // An options object turns off the default exemption for underscore names, which ESLint
        // never had.
        'typescript/no-unused-vars': ['error', {}],
        // The desktop lint runs with --type-aware for no-floating-promises. Every method passed
        // around detached, such as api.pickEngineIni, comes from an object literal that never
        // reads this, so unbound-method reports only false positives.
        'typescript/unbound-method': 'off',
    },
    overrides: [
        {
            // The site exempts underscore-prefixed arguments.
            files: ['apps/site/**'],
            rules: { 'typescript/no-unused-vars': ['error', { argsIgnorePattern: '^_' }] },
        },
        {
            files: ['apps/desktop/scripts/**/*.mts'],
            env: { node: true },
        },
        {
            files: ['apps/desktop/src/renderer/{src,preview}/**/*.{ts,tsx}'],
            plugins: ['eslint', 'typescript', 'react'],
            env: { browser: true },
            rules: {
                'react/rules-of-hooks': 'error',
                'react/exhaustive-deps': 'warn',
                'react/error-boundaries': 'error',
                'react/globals': 'error',
                'react/immutability': 'error',
                'react/preserve-manual-memoization': 'error',
                'react/purity': 'error',
                'react/refs': 'error',
                'react/set-state-in-render': 'error',
                'react/static-components': 'error',
                'react/use-memo': 'error',
                'react/incompatible-library': 'warn',
                'react/unsupported-syntax': 'warn',
                'react/set-state-in-effect': 'off',
                // Codified project invariants (see AGENTS.md). The codebase is clean against
                // all of these today; these rules keep it that way.
                'eslint/no-restricted-syntax': [
                    'error',
                    {
                        selector:
                            "CallExpression[callee.object.name='window'][callee.property.name=/^(alert|confirm|prompt)$/], CallExpression[callee.name=/^(alert|confirm|prompt)$/]",
                        message:
                            'Use the Dialog component (components/Dialog.tsx), never window.confirm/alert/prompt.',
                    },
                    {
                        selector: "JSXOpeningElement[name.name='a']",
                        message:
                            'Open links via api.openExternal (gated through shell_open_external), not a raw <a> element.',
                    },
                    {
                        selector: `JSXAttribute[name.name='className'] Literal[value=/${tailwindColor}/]`,
                        message:
                            'Use a semantic color token from index.css (@theme), not a hardcoded Tailwind color class.',
                    },
                    {
                        selector: `JSXAttribute[name.name='className'] TemplateElement[value.cooked=/${tailwindColor}/]`,
                        message:
                            'Use a semantic color token from index.css (@theme), not a hardcoded Tailwind color class.',
                    },
                    {
                        selector: motionClassSelector('(^|[\\s:!])transition-all(?=[\\s!]|$)'),
                        message:
                            'Name transition properties and use duration-feedback from index.css.',
                    },
                    {
                        selector: motionClassSelector('(^|[\\s:!])(duration|delay)-[0-9\\[(]'),
                        message:
                            'Use duration-feedback, duration-overlay, duration-overlay-exit, or duration-surface from index.css.',
                    },
                    {
                        selector: motionClassSelector(
                            '(^|[\\s:!])ease-(?!(motion|standard)(?=[\\s!]|$))'
                        ),
                        message: 'Use ease-motion or ease-standard from index.css.',
                    },
                    {
                        selector: motionClassSelector('(^|[\\s:!])animate-[\\[(]'),
                        message:
                            'Use a named animation token from index.css, such as animate-overlay-in or animate-drop-status-out.',
                    },
                    {
                        selector:
                            "Program > VariableDeclaration > VariableDeclarator > ObjectExpression CallExpression[callee.name='t']",
                        message:
                            't() calls in a module-scope object literal are evaluated once at import and never react to a locale switch — call t() inside a component (e.g. via useMemo) instead.',
                    },
                    {
                        selector:
                            "Program > VariableDeclaration > VariableDeclarator > ArrayExpression CallExpression[callee.name='t']",
                        message:
                            't() calls in a module-scope array literal are evaluated once at import and never react to a locale switch — call t() inside a component (e.g. via useMemo) instead.',
                    },
                ],
            },
        },
        {
            // bun-types declares vi.mock as returning a promise, so every module mock in a test
            // would read as a floating promise. The rule covers app code only.
            files: ['apps/desktop/src/renderer/{src,preview}/**/*.test.{ts,tsx}'],
            rules: { 'typescript/no-floating-promises': 'off' },
        },
    ],
}

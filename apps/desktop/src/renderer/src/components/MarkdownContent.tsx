import { lazy, Suspense, useEffect } from 'react'
import { SkeletonText } from './Skeleton'

const loadImpl = () => import('./MarkdownContentImpl')
const MarkdownImpl = lazy(() => loadImpl().then((m) => ({ default: m.MarkdownContent })))
const ModworkshopImpl = lazy(() => loadImpl().then((m) => ({ default: m.ModworkshopMarkup })))

/** Warms the renderer chunk during startup idle, so its skeleton fallback rarely shows. */
export function usePrefetchMarkdownRenderer() {
    // Unmounting cancels the timer. A timer started at module scope outlives the preview
    // tests' window and evaluates the chunk after happy-dom has torn the window down.
    useEffect(() => {
        const timer = setTimeout(() => void loadImpl(), 2000)
        return () => clearTimeout(timer)
    }, [])
}

export function MarkdownContent(props: { text: string }) {
    return (
        <Suspense fallback={<SkeletonText />}>
            <MarkdownImpl {...props} />
        </Suspense>
    )
}

export function ModworkshopMarkup(props: {
    text: string
    legacy?: boolean
    onOpenDetail?: (modId: number) => void
}) {
    return (
        <Suspense fallback={<SkeletonText />}>
            <ModworkshopImpl {...props} />
        </Suspense>
    )
}

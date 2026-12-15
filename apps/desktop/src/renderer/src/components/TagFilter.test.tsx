// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from 'vitest'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { t } from '../i18n'
import { TagFilter } from './TagFilter'
import { TooltipProvider } from './Tooltip'

afterEach(() => {
    cleanup()
    vi.restoreAllMocks()
})

it('fits the list into the room between its button and the window edge', () => {
    vi.spyOn(window, 'innerWidth', 'get').mockReturnValue(1000)
    render(
        <TooltipProvider>
            <TagFilter
                tags={[{ id: 1, name: 'Utilities for Modders', color: '' }]}
                include={[]}
                exclude={[]}
                onChange={vi.fn()}
            />
        </TooltipProvider>
    )
    const trigger = screen.getByRole('button', { name: t('browse.tags') })
    vi.spyOn(trigger, 'getBoundingClientRect').mockReturnValue(new DOMRect(800, 0, 120, 30))
    fireEvent.click(trigger)
    expect(screen.getByRole('dialog').style.maxWidth).toBe('min(24rem, 192px)')
})

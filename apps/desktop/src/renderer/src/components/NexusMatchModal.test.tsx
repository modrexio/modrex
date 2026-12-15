// @vitest-environment happy-dom
import { fireEvent, render, screen } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
import { NexusMatchModal } from './NexusMatchModal'

it('lists every match and hands back the file of the one clicked', () => {
    const onChoose = vi.fn()
    render(
        <NexusMatchModal
            modName="foo.pak"
            matches={[
                { modId: 1, fileId: 10, name: 'Foo', author: 'Ann' },
                { modId: 2, fileId: 20, name: 'Foo reupload', author: 'Ben' },
            ]}
            onChoose={onChoose}
            onCancel={vi.fn()}
        />
    )
    expect(screen.getByText('by Ann')).toBeTruthy()
    fireEvent.click(screen.getByText('Foo reupload'))
    expect(onChoose).toHaveBeenCalledWith(20)
})

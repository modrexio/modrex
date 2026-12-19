// @vitest-environment happy-dom
import { describe, it, expect, vi } from 'vitest'
import { act, renderHook } from '@testing-library/react'
import type { ModFolder } from '../../../shared/types'

const deleteFolder = vi.fn<(folderId: string, gamePath: string, gameId: string) => Promise<void>>()
const renameFolder =
    vi.fn<(folderId: string, name: string, gamePath: string, gameId: string) => Promise<void>>()
const createFolder =
    vi.fn<
        (
            name: string,
            parentId: string | null,
            gamePath: string,
            gameId: string
        ) => Promise<ModFolder>
    >()

async function loadHook() {
    vi.resetModules()
    vi.doMock('../api', () => ({ api: { deleteFolder, renameFolder, createFolder } }))
    return (await import('./useFolderActions')).useFolderActions
}

const skins: ModFolder = {
    id: 'f',
    diskName: '001_Skins',
    displayName: 'Skins',
    priority: 1,
    parentId: null,
}

describe('useFolderActions delete', () => {
    it('reports a folder that could not be deleted and still refreshes', async () => {
        deleteFolder.mockRejectedValue('001_A_P.utoc is in the way')
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useFolderActions = await loadHook()
        const { result } = renderHook(() => useFolderActions('C:/game', [skins], onRefresh, 'pd3'))

        act(() => result.current.handleDeleteFolder('f'))
        await act(() => result.current.confirmDeleteFolder())

        expect(deleteFolder).toHaveBeenCalledWith('f', 'C:/game', 'pd3')
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.folderActionError).toContain('Skins')
        expect(result.current.folderActionError).toContain('is in the way')
    })
})

describe('useFolderActions rename', () => {
    it('closes the rename field and reports a rename that failed', async () => {
        renameFolder.mockRejectedValue('access denied')
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useFolderActions = await loadHook()
        const { result } = renderHook(() => useFolderActions('C:/game', [skins], onRefresh, 'pd3'))

        act(() => result.current.startRename(skins))
        act(() => result.current.setRenameValue('  Textures  '))
        await act(() => result.current.commitRename('f'))

        expect(renameFolder).toHaveBeenCalledWith('f', 'Textures', 'C:/game', 'pd3')
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.renamingFolderId).toBeNull()
        expect(result.current.folderActionError).toContain('Skins')
        expect(result.current.folderActionError).toContain('access denied')
    })
})

describe('useFolderActions create', () => {
    it('closes the new folder field and reports a folder that could not be created', async () => {
        createFolder.mockRejectedValue('access denied')
        const onRefresh = vi.fn().mockResolvedValue(undefined)
        const useFolderActions = await loadHook()
        const { result } = renderHook(() => useFolderActions('C:/game', [skins], onRefresh, 'pd3'))

        act(() => result.current.startCreateFolder('f'))
        act(() => result.current.setNewFolderName(' Maps '))
        await act(() => result.current.handleCreateFolder())

        expect(createFolder).toHaveBeenCalledWith('Maps', 'f', 'C:/game', 'pd3')
        expect(onRefresh).toHaveBeenCalledTimes(1)
        expect(result.current.creatingFolderParentId).toBeUndefined()
        expect(result.current.folderActionError).toContain('Maps')
        expect(result.current.folderActionError).toContain('access denied')
    })
})

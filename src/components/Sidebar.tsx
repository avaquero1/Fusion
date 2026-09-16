import { useEffect, useRef, useState } from 'react'
import { Conversation, Folder, relativeTime } from '../lib/api'

interface Props {
  conversations: Conversation[]
  folders: Folder[]
  activeId: number | null
  query: string
  onQuery: (q: string) => void
  onSelect: (id: number) => void
  onNew: (folderId: number | null) => void
  onDelete: (id: number) => void
  onRename: (id: number, title: string) => void
  onMove: (id: number, folderId: number | null) => void
  onCreateFolder: (name: string) => void
  onRenameFolder: (id: number, name: string) => void
  onDeleteFolder: (id: number) => void
}

type MenuTarget = { kind: 'conv' | 'folder'; id: number } | null
type RenameTarget = { kind: 'conv' | 'folder'; id: number; value: string } | null

export function Sidebar(props: Props) {
  const { conversations, folders, activeId, query, onQuery } = props
  const [menu, setMenu] = useState<MenuTarget>(null)
  const [renaming, setRenaming] = useState<RenameTarget>(null)
  const [confirmDelete, setConfirmDelete] = useState<MenuTarget>(null)
  const [collapsed, setCollapsed] = useState<Set<number>>(new Set())
  const [addingFolder, setAddingFolder] = useState(false)
  const [newFolderName, setNewFolderName] = useState('')
  // Enter commits AND blurs the input (the row unmounts), so without a guard
  // the same name would be created twice.
  const creatingFolder = useRef(false)
  const [dropTarget, setDropTarget] = useState<number | 'unfiled' | null>(null)
  const searchRef = useRef<HTMLInputElement>(null)

  // Click-away closes any open menu / pending confirm; Ctrl+K jumps to search.
  useEffect(() => {
    const close = (e: MouseEvent) => {
      if (!(e.target as HTMLElement).closest('.menuPop, .rowMenuBtn')) {
        setMenu(null)
        setConfirmDelete(null)
      }
    }
    const keys = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'k') {
        e.preventDefault()
        searchRef.current?.focus()
        searchRef.current?.select()
      }
    }
    document.addEventListener('mousedown', close)
    document.addEventListener('keydown', keys)
    return () => {
      document.removeEventListener('mousedown', close)
      document.removeEventListener('keydown', keys)
    }
  }, [])

  const dropProps = (target: number | 'unfiled') => ({
    onDragOver: (e: React.DragEvent) => {
      e.preventDefault()
      setDropTarget(target)
    },
    onDragLeave: () => setDropTarget((t) => (t === target ? null : t)),
    onDrop: (e: React.DragEvent) => {
      e.preventDefault()
      setDropTarget(null)
      const id = Number(e.dataTransfer.getData('text/fusion-conv'))
      if (id) props.onMove(id, target === 'unfiled' ? null : target)
    }
  })

  const searching = query.trim().length > 0
  const unfiled = conversations.filter((c) => c.folder_id === null)
  const byFolder = (id: number) => conversations.filter((c) => c.folder_id === id)

  const toggleCollapsed = (id: number) => {
    setCollapsed((s) => {
      const next = new Set(s)
      if (next.has(id)) next.delete(id)
      else next.add(id)
      return next
    })
  }

  const commitRename = () => {
    if (!renaming) return
    const value = renaming.value.trim()
    if (value) {
      if (renaming.kind === 'conv') props.onRename(renaming.id, value)
      else props.onRenameFolder(renaming.id, value)
    }
    setRenaming(null)
  }

  const commitNewFolder = () => {
    const name = newFolderName.trim()
    if (!name || creatingFolder.current) {
      setAddingFolder(false)
      return
    }
    creatingFolder.current = true
    props.onCreateFolder(name)
    setNewFolderName('')
    setAddingFolder(false)
    queueMicrotask(() => {
      creatingFolder.current = false
    })
  }

  const renderConvRow = (c: Conversation) => {
    if (renaming?.kind === 'conv' && renaming.id === c.id) {
      return (
        <div className="convItem" key={c.id}>
          <input
            className="inlineInput"
            autoFocus
            value={renaming.value}
            onChange={(e) => setRenaming({ ...renaming, value: e.target.value })}
            onKeyDown={(e) => {
              if (e.key === 'Enter') commitRename()
              if (e.key === 'Escape') setRenaming(null)
            }}
            onBlur={commitRename}
          />
        </div>
      )
    }
    const menuOpen = menu?.kind === 'conv' && menu.id === c.id
    const confirming = confirmDelete?.kind === 'conv' && confirmDelete.id === c.id
    return (
      <div
        key={c.id}
        className={`convItem${c.id === activeId ? ' active' : ''}`}
        onClick={() => props.onSelect(c.id)}
        draggable
        onDragStart={(e) => {
          e.dataTransfer.setData('text/fusion-conv', String(c.id))
          e.dataTransfer.effectAllowed = 'move'
        }}
      >
        <div className="convMain">
          <span className="convTitle">{c.title}</span>
          <span className="convTime">{relativeTime(c.updated_at)}</span>
        </div>
        <button
          className="rowMenuBtn"
          aria-label="Chat menu"
          onClick={(e) => {
            e.stopPropagation()
            setConfirmDelete(null)
            setMenu(menuOpen ? null : { kind: 'conv', id: c.id })
          }}
        >
          ⋯
        </button>
        {menuOpen && (
          <div className="menuPop" onClick={(e) => e.stopPropagation()}>
            <button
              className="menuItem"
              onClick={() => {
                setMenu(null)
                setRenaming({ kind: 'conv', id: c.id, value: c.title })
              }}
            >
              Rename
            </button>
            {folders
              .filter((f) => f.id !== c.folder_id)
              .map((f) => (
                <button
                  className="menuItem"
                  key={f.id}
                  onClick={() => {
                    setMenu(null)
                    props.onMove(c.id, f.id)
                  }}
                >
                  Move to {f.name}
                </button>
              ))}
            {c.folder_id !== null && (
              <button
                className="menuItem"
                onClick={() => {
                  setMenu(null)
                  props.onMove(c.id, null)
                }}
              >
                Remove from project
              </button>
            )}
            <button
              className={`menuItem danger`}
              onClick={() => {
                if (confirming) {
                  setMenu(null)
                  setConfirmDelete(null)
                  props.onDelete(c.id)
                } else {
                  setConfirmDelete({ kind: 'conv', id: c.id })
                }
              }}
            >
              {confirming ? 'Really delete?' : 'Delete'}
            </button>
          </div>
        )}
      </div>
    )
  }

  const renderFolder = (f: Folder) => {
    const convs = byFolder(f.id)
    const isCollapsed = collapsed.has(f.id)
    const menuOpen = menu?.kind === 'folder' && menu.id === f.id
    const confirming = confirmDelete?.kind === 'folder' && confirmDelete.id === f.id
    const isRenaming = renaming?.kind === 'folder' && renaming.id === f.id
    return (
      <div key={f.id}>
        <div
          className={`folderRow${dropTarget === f.id ? ' dropTarget' : ''}`}
          onClick={() => toggleCollapsed(f.id)}
          {...dropProps(f.id)}
        >
          <span className="folderChevron">{isCollapsed ? '▸' : '▾'}</span>
          {isRenaming ? (
            <input
              className="inlineInput"
              autoFocus
              value={renaming.value}
              onClick={(e) => e.stopPropagation()}
              onChange={(e) => setRenaming({ ...renaming, value: e.target.value })}
              onKeyDown={(e) => {
                if (e.key === 'Enter') commitRename()
                if (e.key === 'Escape') setRenaming(null)
              }}
              onBlur={commitRename}
            />
          ) : (
            <>
              <span className="folderName">{f.name}</span>
              <span className="folderCount">{convs.length}</span>
            </>
          )}
          <button
            className="rowMenuBtn"
            aria-label="Project menu"
            onClick={(e) => {
              e.stopPropagation()
              setConfirmDelete(null)
              setMenu(menuOpen ? null : { kind: 'folder', id: f.id })
            }}
          >
            ⋯
          </button>
          {menuOpen && (
            <div className="menuPop" onClick={(e) => e.stopPropagation()}>
              <button
                className="menuItem"
                onClick={() => {
                  setMenu(null)
                  props.onNew(f.id)
                }}
              >
                New chat here
              </button>
              <button
                className="menuItem"
                onClick={() => {
                  setMenu(null)
                  setRenaming({ kind: 'folder', id: f.id, value: f.name })
                }}
              >
                Rename
              </button>
              <button
                className="menuItem danger"
                onClick={() => {
                  if (confirming) {
                    setMenu(null)
                    setConfirmDelete(null)
                    props.onDeleteFolder(f.id)
                  } else {
                    setConfirmDelete({ kind: 'folder', id: f.id })
                  }
                }}
              >
                {confirming ? 'Really delete?' : 'Delete project'}
              </button>
            </div>
          )}
        </div>
        {!isCollapsed && <div className="folderConvs">{convs.map(renderConvRow)}</div>}
      </div>
    )
  }

  return (
    <aside className="panel sidebar">
      <div className="brand">
        <span className="brandGlyph">✦</span> Fusion
      </div>
      <input
        ref={searchRef}
        className="search"
        type="text"
        data-tour="sidebar-search"
        placeholder="Search conversations   Ctrl+K"
        value={query}
        onChange={(e) => onQuery(e.target.value)}
        onKeyDown={(e) => e.key === 'Escape' && onQuery('')}
      />
      <button
        className="btn btnPrimary newChat"
        data-tour="sidebar-new"
        onClick={() => props.onNew(null)}
      >
        + New chat
      </button>
      <div className="convList">
        {searching ? (
          conversations.length === 0 ? (
            <div className="convEmpty">Nothing matches that search.</div>
          ) : (
            conversations.map(renderConvRow)
          )
        ) : (
          <>
            <div className="sideHeading" data-tour="sidebar-projects">
              Projects
              <button
                className="rowMenuBtn always"
                title="New project"
                onClick={() => {
                  setAddingFolder(true)
                  setNewFolderName('')
                }}
              >
                +
              </button>
            </div>
            {addingFolder && (
              <div className="folderRow">
                <span className="folderChevron">▾</span>
                <input
                  className="inlineInput"
                  autoFocus
                  placeholder="Project name"
                  value={newFolderName}
                  onChange={(e) => setNewFolderName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter' && newFolderName.trim()) {
                      e.preventDefault()
                      commitNewFolder()
                    }
                    if (e.key === 'Escape') setAddingFolder(false)
                  }}
                  onBlur={commitNewFolder}
                />
              </div>
            )}
            {folders.length === 0 && !addingFolder && (
              <div className="convEmpty small">No projects yet — group chats with +</div>
            )}
            {folders.map(renderFolder)}
            <div
              className={`sideHeading${dropTarget === 'unfiled' ? ' dropTarget' : ''}`}
              {...dropProps('unfiled')}
            >
              Chats
            </div>
            {unfiled.length === 0 ? (
              <div className="convEmpty small">No loose chats.</div>
            ) : (
              unfiled.map(renderConvRow)
            )}
          </>
        )}
      </div>
    </aside>
  )
}

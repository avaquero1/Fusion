import { useCallback, useEffect, useRef, useState } from 'react'
import {
  api,
  AppConfig,
  ChatCancelled,
  ChatDelta,
  ChatDone,
  ChatError,
  ChatPhase,
  Conversation,
  Folder,
  FusionStage,
  Message,
  Readiness,
  UiState,
  WorkerInfo,
  onEvent,
  workerName
} from './lib/api'
import { Sidebar } from './components/Sidebar'
import { Chat, LiveReply } from './components/Chat'
import { Settings } from './components/Settings'
import { SetupWizard } from './components/SetupWizard'
import { Tour, TOUR_STEPS } from './components/Tour'

// Patch set §5.3: live replies and drafts are keyed BY CONVERSATION, and
// events for background conversations update their own entries instead of
// being dropped — the original's single global `live`/`draftBackup` caused
// the stuck-bubble and wrong-draft bugs (REVIEW §5.1, §5.2).
//
// v1.1.0 (persist-on-success): the backend no longer writes the user message
// when a send starts — user message and reply are committed together once the
// provider succeeds. So the message the user just sent exists only here, in
// `pendingDrafts`, until chat:done; switching away and back mid-reply re-shows
// it through `withPendingMessage`. Request ids are generated on this side
// (`req-<conversation>-<uuid>`) so the live bubble exists before the first
// delta can arrive, and every list/messages fetch carries a sequence number
// so a slow response can never overwrite a newer one.

const NO_CONV = 0 // draft key while no conversation exists yet

export default function App() {
  const [conversations, setConversations] = useState<Conversation[]>([])
  const [folders, setFolders] = useState<Folder[]>([])
  const [activeId, setActiveId] = useState<number | null>(null)
  const [messages, setMessages] = useState<Message[]>([])
  const [query, setQuery] = useState('')
  const [config, setConfig] = useState<AppConfig | null>(null)
  const [workers, setWorkers] = useState<WorkerInfo[]>([])
  const [settingsOpen, setSettingsOpen] = useState(false)
  const [readiness, setReadiness] = useState<Readiness | null>(null)
  const [uiState, setUiState] = useState<UiState | null>(null)
  const [tourOpen, setTourOpen] = useState(false)
  const [liveByConv, setLiveByConv] = useState<Map<number, LiveReply>>(new Map())
  const [error, setError] = useState<string | null>(null)
  const [drafts, setDrafts] = useState<Map<number, string>>(new Map())
  const pendingDrafts = useRef(new Map<number, { content: string; createdAt: number }>())
  // True from the moment a send starts until its live entry exists. Creating
  // a brand-new conversation takes two round trips, during which the composer
  // is not yet `busy`; without this guard a repeated Enter would create a
  // second conversation and send the same message twice.
  const sending = useRef(false)
  const activeIdRef = useRef<number | null>(null)
  const queryRef = useRef('')
  const conversationRequest = useRef(0)
  const messageRequest = useRef(0)
  activeIdRef.current = activeId
  queryRef.current = query

  const setLiveFor = (id: number, update: (l: LiveReply | undefined) => LiveReply | undefined) => {
    setLiveByConv((m) => {
      const next = new Map(m)
      const updated = update(next.get(id))
      if (updated === undefined) next.delete(id)
      else next.set(id, updated)
      return next
    })
  }

  const setDraftFor = (id: number, value: string) => {
    setDrafts((m) => {
      const next = new Map(m)
      if (value) next.set(id, value)
      else next.delete(id)
      return next
    })
  }

  // The user message is not persisted until the reply succeeds, so a freshly
  // loaded message list is missing it while a send is in flight — append the
  // optimistic bubble (id -1) from the pending draft unless one is already
  // there.
  const withPendingMessage = useCallback((conversationId: number, next: Message[]) => {
    const pending = pendingDrafts.current.get(conversationId)
    if (!pending || next.some((message) => message.id === -1)) return next
    return [
      ...next,
      {
        id: -1,
        conversation_id: conversationId,
        role: 'user' as const,
        worker_id: null,
        content: pending.content,
        created_at: pending.createdAt
      }
    ]
  }, [])

  const refreshConversations = useCallback(async (q: string) => {
    const request = ++conversationRequest.current
    const list = q.trim() ? await api.searchConversations(q) : await api.listConversations()
    if (request === conversationRequest.current) setConversations(list)
    return list
  }, [])

  const refreshReadiness = useCallback(
    () => api.readiness().then(setReadiness).catch(() => {}),
    []
  )

  // Boot. Each load is applied independently: one failing call must not leave
  // the app without a config (which would disable Settings) or without a UI
  // state (which would hide onboarding) with no way to recover.
  useEffect(() => {
    const settle = <T,>(p: Promise<T>, apply: (v: T) => void) =>
      p.then(apply).catch((e) => setError(String(e)))

    settle(api.listConversations(), (list) => {
      setConversations(list)
      if (list.length > 0) setActiveId(list[0].id)
    })
    settle(api.listFolders(), setFolders)
    settle(api.getConfig(), setConfig)
    settle(api.listWorkers(), setWorkers)
    settle(api.readiness(), setReadiness)
    settle(api.getUiState(), (ui) => {
      setUiState(ui)
      // Returning user who never finished the tour gets it once; a first-run
      // user gets it after the setup wizard instead.
      if (ui.setup_complete && !ui.tour_completed) setTourOpen(true)
    })
  }, [])

  const persistUiState = async (next: UiState) => {
    setUiState(next)
    await api.setUiState(next).catch(() => {})
  }

  const finishSetup = async () => {
    const next: UiState = { setup_complete: true, tour_completed: uiState?.tour_completed ?? false }
    await persistUiState(next)
    await refreshReadiness()
    if (!next.tour_completed) setTourOpen(true)
  }

  // Skipping counts as done: the tour never nags, and Settings can replay it.
  const closeTour = async () => {
    setTourOpen(false)
    await persistUiState({ setup_complete: true, tour_completed: true })
  }

  const replayTour = () => {
    setSettingsOpen(false)
    setTourOpen(true)
  }

  // Search — debounced so a fast typist does not fire one FTS query per key.
  useEffect(() => {
    const timer = window.setTimeout(() => {
      refreshConversations(query).catch((e) => setError(String(e)))
    }, 150)
    return () => window.clearTimeout(timer)
  }, [query, refreshConversations])

  // Load messages on conversation switch + resync in-flight state from the
  // backend's authoritative snapshot (live_snapshot command). The result is
  // applied only if this is still the latest request for the conversation
  // that is still active.
  useEffect(() => {
    const request = ++messageRequest.current
    if (activeId === null) {
      setMessages([])
      return
    }
    setMessages([])
    api
      .getMessages(activeId)
      .then((next) => {
        if (request === messageRequest.current && activeIdRef.current === activeId) {
          setMessages(withPendingMessage(activeId, next))
        }
      })
      .catch((e) => {
        if (request === messageRequest.current && activeIdRef.current === activeId) {
          setMessages([])
          setError(String(e))
        }
      })
    api
      .liveSnapshot(activeId)
      .then((snap) => {
        setLiveFor(activeId, (l) => {
          if (snap) {
            // The snapshot only fills in a MISSING entry. A local entry for
            // the same request already receives every delta directly and is
            // at least as new as the snapshot; replacing it could drop text,
            // or — if chat:done landed while the snapshot was in flight —
            // resurrect a finished run as a bubble nothing will ever clear.
            if (l && l.requestId === snap.request_id) return l
            return {
              requestId: snap.request_id,
              phase: snap.phase,
              text: snap.text,
              fused: snap.fused,
              warnings: snap.warnings,
              startedAt: snap.started_at
            }
          }
          // The live entry is created before send_message is invoked, so a
          // snapshot taken while that call is still reserving its slot comes
          // back empty; keep the local entry while a send is pending.
          return pendingDrafts.current.has(activeId) ? l : undefined
        })
      })
      .catch(() => {})
    setError(null)
  }, [activeId, withPendingMessage])

  // Streaming events — every handler is keyed by the EVENT's conversation and
  // request id, so a late event from a cancelled run cannot touch a newer one.
  useEffect(() => {
    const updateLive = (
      conversationId: number,
      requestId: string,
      updater: (current: LiveReply) => LiveReply
    ) => {
      setLiveFor(conversationId, (l) => (l && l.requestId === requestId ? updater(l) : l))
    }
    const finishLive = (conversationId: number, requestId: string) => {
      setLiveFor(conversationId, (l) => (l && l.requestId === requestId ? undefined : l))
    }
    const reloadIfActive = (conversationId: number) => {
      if (conversationId !== activeIdRef.current) return
      const request = ++messageRequest.current
      api
        .getMessages(conversationId)
        .then((next) => {
          if (request === messageRequest.current && activeIdRef.current === conversationId) {
            setMessages(withPendingMessage(conversationId, next))
          }
        })
        .catch((e) => setError(String(e)))
    }

    const unlisteners: Promise<() => void>[] = [
      onEvent<ChatPhase>('chat:phase', (p) => {
        updateLive(p.conversation_id, p.request_id, (current) => ({ ...current, phase: p.phase }))
      }),
      onEvent<FusionStage>('fusion:stage', (p) => {
        if (p.status !== 'failed') return
        const warning =
          p.stage === 'panel'
            ? `${workerName(p.worker)} dropped out of the panel`
            : p.stage === 'judge'
              ? `The judge (${workerName(p.worker)}) failed — drafts go forward unweighed`
              : `${workerName(p.worker)} (synthesizer) failed`
        updateLive(p.conversation_id, p.request_id, (current) =>
          current.warnings.includes(warning)
            ? current
            : { ...current, warnings: [...current.warnings, warning] }
        )
      }),
      onEvent<ChatDelta>('chat:delta', (p) => {
        updateLive(p.conversation_id, p.request_id, (current) => ({
          ...current,
          text: current.text + p.text
        }))
      }),
      onEvent<ChatDone>('chat:done', (p) => {
        finishLive(p.conversation_id, p.request_id)
        pendingDrafts.current.delete(p.conversation_id)
        setDraftFor(p.conversation_id, '')
        if (p.conversation_id === activeIdRef.current) {
          setMessages((m) => {
            const withoutTemp = m.filter((x) => x.id !== -1)
            return [
              ...withoutTemp.filter((x) => x.id !== p.user_message.id),
              p.user_message,
              p.message
            ]
          })
        }
        refreshConversations(queryRef.current).catch((e) => setError(String(e)))
      }),
      onEvent<ChatError>('chat:error', (p) => {
        finishLive(p.conversation_id, p.request_id)
        const backup = pendingDrafts.current.get(p.conversation_id)?.content ?? ''
        pendingDrafts.current.delete(p.conversation_id)
        setDraftFor(p.conversation_id, backup)
        if (p.conversation_id === activeIdRef.current) {
          setError(p.message)
          reloadIfActive(p.conversation_id)
        }
      }),
      onEvent<ChatCancelled>('chat:cancelled', (p) => {
        finishLive(p.conversation_id, p.request_id)
        const backup = pendingDrafts.current.get(p.conversation_id)?.content ?? ''
        pendingDrafts.current.delete(p.conversation_id)
        setDraftFor(p.conversation_id, backup)
        reloadIfActive(p.conversation_id)
      })
    ]
    return () => {
      unlisteners.forEach((u) => u.then((fn) => fn()))
    }
  }, [refreshConversations, withPendingMessage])

  const newChat = async (folderId: number | null) => {
    try {
      const conv = await api.createConversation()
      if (folderId !== null) await api.setConversationFolder(conv.id, folderId)
      setQuery('')
      await refreshConversations('')
      setActiveId(conv.id)
    } catch (e) {
      setError(String(e))
    }
  }

  const renameConv = async (id: number, title: string) => {
    try {
      await api.renameConversation(id, title)
      await refreshConversations(queryRef.current)
    } catch (e) {
      setError(String(e))
    }
  }

  const moveConv = async (id: number, folderId: number | null) => {
    try {
      await api.setConversationFolder(id, folderId)
      await refreshConversations(queryRef.current)
    } catch (e) {
      setError(String(e))
    }
  }

  const refreshFolders = () =>
    api
      .listFolders()
      .then(setFolders)
      .catch((e) => setError(String(e)))

  const createFolder = async (name: string) => {
    try {
      await api.createFolder(name)
      await refreshFolders()
    } catch (e) {
      setError(String(e))
    }
  }

  const renameFolder = async (id: number, name: string) => {
    try {
      await api.renameFolder(id, name)
      await refreshFolders()
    } catch (e) {
      setError(String(e))
    }
  }

  const deleteFolder = async (id: number) => {
    try {
      await api.deleteFolder(id)
      await refreshFolders()
      await refreshConversations(queryRef.current)
    } catch (e) {
      setError(String(e))
    }
  }

  const send = async (content: string) => {
    if (sending.current) return
    sending.current = true
    let convId = activeId
    if (convId === null) {
      try {
        const conv = await api.createConversation()
        await refreshConversations(queryRef.current)
        setActiveId(conv.id)
        convId = conv.id
      } catch (e) {
        sending.current = false
        setError(String(e))
        return
      }
      // Carry the typed draft over to the new conversation's key.
      setDraftFor(NO_CONV, '')
    }
    setError(null)
    const fused = !!config?.fuse
    const requestId = `req-${convId}-${crypto.randomUUID()}`
    const startedAt = Date.now()
    pendingDrafts.current.set(convId, { content, createdAt: startedAt })
    setDraftFor(convId, '')
    // Optimistic user bubble (id -1) until chat:done replaces it.
    setMessages((m) => [
      ...m,
      {
        id: -1,
        conversation_id: convId,
        role: 'user',
        worker_id: null,
        content,
        created_at: startedAt
      }
    ])
    // The live entry exists BEFORE the invoke: the request id is ours, so the
    // first delta cannot race the command's return value.
    setLiveFor(convId, () => ({
      requestId,
      phase: fused ? 'panel' : null,
      text: '',
      fused,
      warnings: [],
      startedAt
    }))
    // From here on `busy` keeps the composer closed for this conversation.
    sending.current = false
    try {
      await api.sendMessage(convId, content, requestId)
    } catch (e) {
      pendingDrafts.current.delete(convId)
      setLiveFor(convId, (l) => (l && l.requestId === requestId ? undefined : l))
      setDraftFor(convId, content)
      // The transcript and the error line belong to whichever conversation is
      // on screen now — the user may have moved on while the call was out.
      if (activeIdRef.current === convId) {
        setMessages((m) => m.filter((x) => x.id !== -1))
        setError(String(e))
      }
    }
  }

  const stop = () => {
    if (activeId !== null && liveByConv.has(activeId)) {
      api.cancelReply(activeId).catch((e) => setError(String(e)))
    }
  }

  // Config writes revert the optimistic UI if they fail, so the pill can
  // never show a setting the backend did not accept.
  const toggleFuse = async () => {
    if (!config) return
    const previous = config
    const next = { ...config, fuse: !config.fuse }
    setConfig(next)
    try {
      await api.setConfig(next)
      // Fuse changes the required cast (panel + judge + synth vs one worker).
      await refreshReadiness()
    } catch (e) {
      setConfig(previous)
      setError(String(e))
    }
  }

  // D4: Save merges onto the LATEST persisted config — the fuse pill is the
  // only field mutable outside the modal, so it is preserved (fixes the
  // original's stale-snapshot clobber, REVIEW §5.6). The write happens first;
  // a rejection (e.g. the backend's config validation) propagates to Settings,
  // which shows it and stays open, and nothing local changes.
  const saveSettings = async (next: AppConfig): Promise<void> => {
    let merged = next
    try {
      const latest = await api.getConfig()
      merged = { ...next, fuse: latest.fuse }
    } catch {
      // fall back to the modal's view
    }
    await api.setConfig(merged)
    setConfig(merged)
    // The cast may have changed, so what counts as "connected" changes too.
    await refreshReadiness()
    setSettingsOpen(false)
  }

  const deleteConv = async (id: number) => {
    try {
      await api.deleteConversation(id)
      setLiveFor(id, () => undefined)
      pendingDrafts.current.delete(id)
      setDraftFor(id, '')
      const list = await refreshConversations(queryRef.current)
      if (activeId === id) setActiveId(list.length > 0 ? list[0].id : null)
    } catch (e) {
      setError(String(e))
    }
  }

  const activeTitle = conversations.find((c) => c.id === activeId)?.title ?? 'New chat'
  const draftKey = activeId ?? NO_CONV
  const live = activeId !== null ? liveByConv.get(activeId) ?? null : null

  return (
    <>
      <div className="backdrop" />
      <div className="shell">
        <Sidebar
          conversations={conversations}
          folders={folders}
          activeId={activeId}
          query={query}
          onQuery={setQuery}
          onSelect={setActiveId}
          onNew={newChat}
          onDelete={deleteConv}
          onRename={renameConv}
          onMove={moveConv}
          onCreateFolder={createFolder}
          onRenameFolder={renameFolder}
          onDeleteFolder={deleteFolder}
        />
        <Chat
          title={activeTitle}
          messages={messages}
          live={live}
          error={error}
          fuse={!!config?.fuse}
          readiness={readiness}
          onToggleFuse={toggleFuse}
          onOpenSettings={() => setSettingsOpen(true)}
          onSend={send}
          onStop={stop}
          draft={drafts.get(draftKey) ?? ''}
          onDraft={(v) => setDraftFor(draftKey, v)}
        />
      </div>
      {settingsOpen && config && (
        <Settings
          config={config}
          workers={workers}
          onSave={saveSettings}
          onClose={() => setSettingsOpen(false)}
          onReplayTour={replayTour}
          onCredentialsChanged={refreshReadiness}
        />
      )}
      {uiState && !uiState.setup_complete && <SetupWizard onDone={finishSetup} />}
      {tourOpen && uiState?.setup_complete && (
        <Tour steps={TOUR_STEPS} onClose={closeTour} />
      )}
    </>
  )
}

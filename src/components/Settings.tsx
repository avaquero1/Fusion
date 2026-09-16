import { useEffect, useState } from 'react'
import { api, AppConfig, Readiness, TestResult, WorkerInfo, workerName, shortModel } from '../lib/api'
import { KEY_CARDS, PROVIDER_FOR } from '../lib/providers'

interface Props {
  config: AppConfig
  workers: WorkerInfo[]
  onSave: (config: AppConfig) => Promise<void>
  onClose: () => void
  onReplayTour: () => void
  onCredentialsChanged: () => void
}

export function Settings({
  config,
  workers,
  onSave,
  onClose,
  onReplayTour,
  onCredentialsChanged
}: Props) {
  const [draft, setDraft] = useState<AppConfig>({ ...config, models: { ...config.models } })
  const [secrets, setSecrets] = useState<Record<string, boolean>>({})
  const [keyInputs, setKeyInputs] = useState<Record<string, string>>({})
  const [tests, setTests] = useState<Record<string, TestResult | 'testing'>>({})
  const [modelOptions, setModelOptions] = useState<Record<string, string[]>>({})
  const [readiness, setReadiness] = useState<Readiness | null>(null)
  const [confirmPurge, setConfirmPurge] = useState(false)
  const [actionError, setActionError] = useState<string | null>(null)
  const [saving, setSaving] = useState(false)

  const refreshSecrets = () => {
    api
      .secretStatus()
      .then(setSecrets)
      .catch((e) => setActionError(String(e)))
    api.readiness().then(setReadiness).catch(() => {})
    onCredentialsChanged()
  }
  useEffect(() => {
    refreshSecrets()
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // Esc closes the drawer (WebView2 has no native dialogs to lean on).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => e.key === 'Escape' && onClose()
    document.addEventListener('keydown', onKey)
    return () => document.removeEventListener('keydown', onKey)
  }, [onClose])

  // Model dropdown options: NVIDIA's list is fetched live with the stored key
  // (both NVIDIA slots share it, and the operator picks each slot's model
  // from that live catalog); Claude and MiniMax are curated by the backend.
  useEffect(() => {
    for (const provider of ['claude', 'minimax', 'nvidia']) {
      api
        .listModels(provider)
        .then((models) => setModelOptions((m) => ({ ...m, [provider]: models })))
        .catch(() => {})
    }
  }, [])

  const saveKey = async (account: string) => {
    const value = keyInputs[account]?.trim()
    if (!value) return
    try {
      setActionError(null)
      await api.setSecret(account, value)
      setKeyInputs((k) => ({ ...k, [account]: '' }))
      refreshSecrets()
    } catch (e) {
      setActionError(String(e))
    }
  }

  const clearKey = async (account: string) => {
    try {
      setActionError(null)
      await api.clearSecret(account)
      refreshSecrets()
    } catch (e) {
      setActionError(String(e))
    }
  }

  /** A worker with no credential can still be configured — it is just marked
   *  so the cast never looks healthy when it is not. */
  const isReady = (workerId: string) => readiness?.ready[workerId] ?? true
  // NVIDIA slots are generic — show which model currently fills each one.
  const castLabel = (w: WorkerInfo): string =>
    w.needs === 'nvidia' ? `${w.name} · ${shortModel(draft.models[w.id] || w.default_model)}` : w.name
  const optionLabel = (w: WorkerInfo) =>
    isReady(w.id) ? castLabel(w) : `${castLabel(w)} — not connected`

  const runTest = async (workerId: string) => {
    setTests((t) => ({ ...t, [workerId]: 'testing' }))
    try {
      const result = await api.testWorker(workerId)
      setTests((t) => ({ ...t, [workerId]: result }))
    } catch (e) {
      setTests((t) => ({ ...t, [workerId]: { ok: false, latency_ms: null, detail: String(e) } }))
    }
  }

  const togglePanel = (id: string) => {
    setDraft((d) => ({
      ...d,
      panel: d.panel.includes(id) ? d.panel.filter((p) => p !== id) : [...d.panel, id]
    }))
  }

  const dotFor = (workerId: string, hasCred: boolean): string => {
    const t = tests[workerId]
    if (t && t !== 'testing') return t.ok ? 'good' : 'bad'
    return hasCred ? 'good' : ''
  }

  return (
    <div className="overlay" onMouseDown={(e) => e.target === e.currentTarget && onClose()}>
      <div className="modal">
        <h2 className="modalTitle">Settings</h2>
        <div className="modalScroll">
          <h3 className="sectionTitle">Connections</h3>
          {KEY_CARDS.map((card) => {
            const keySaved = secrets[card.account] ?? false
            const ambient = card.account === 'claude' && !keySaved && (secrets.claude_ambient ?? false)
            const hasCred = keySaved || ambient
            const detail = keySaved
              ? 'Key saved'
              : ambient
                ? 'Using your local Claude Code session'
                : card.account === 'claude'
                  ? 'No key and no local Claude Code session'
                  : 'No key'
            return (
              <div className="workerCard" key={card.account}>
                <div className="workerRow">
                  <span className={`dot ${dotFor(card.workers[0], hasCred)}`} />
                  <span className="workerName">{card.label}</span>
                  <span className="workerDetail">{detail}</span>
                  {hasCred && (
                    <>
                      {card.workers.map((w) => (
                        <button className="btn btnGlass btnSmall" key={w} onClick={() => runTest(w)}>
                          {tests[w] === 'testing' ? 'Testing…' : `Test ${workerName(w)}`}
                        </button>
                      ))}
                      {keySaved && (
                        <button className="btn btnGlass btnSmall" onClick={() => clearKey(card.account)}>
                          Remove
                        </button>
                      )}
                    </>
                  )}
                </div>
                {card.workers.map((w) => {
                  const t = tests[w]
                  return t && t !== 'testing' ? (
                    <div className="workerDetail" key={w}>
                      {workerName(w)}: {t.ok ? `Connected (${t.latency_ms}ms)` : t.detail}
                    </div>
                  ) : null
                })}
                <div className="keyRow">
                  <input
                    className="keyInput"
                    type="password"
                    placeholder={hasCred ? 'Replace key…' : 'Paste key…'}
                    value={keyInputs[card.account] ?? ''}
                    onChange={(e) => setKeyInputs((k) => ({ ...k, [card.account]: e.target.value }))}
                    onKeyDown={(e) => e.key === 'Enter' && saveKey(card.account)}
                  />
                  <button
                    className="btn btnPrimary btnSmall"
                    disabled={!keyInputs[card.account]?.trim()}
                    onClick={() => saveKey(card.account)}
                  >
                    Save
                  </button>
                </div>
                <div className="hint hintRow">
                  <span>{card.hint}</span>
                  {card.url && (
                    <button
                      className="linkBtn"
                      onClick={() => api.openExternal(card.url!).catch(() => {})}
                    >
                      Get a key ↗
                    </button>
                  )}
                </div>
              </div>
            )
          })}
          <div className="workerCard">
            <div className="workerRow">
              <span className={`dot ${secrets.codex ? 'good' : ''}`} />
              <span className="workerName">Codex</span>
              <span className="workerDetail">
                {secrets.codex ? 'Using your Codex sign-in' : 'Install Codex and run `codex login`'}
              </span>
              {secrets.codex && (
                <button className="btn btnGlass btnSmall" onClick={() => runTest('codex')}>
                  {tests.codex === 'testing' ? 'Testing…' : 'Test'}
                </button>
              )}
            </div>
            {tests.codex && tests.codex !== 'testing' && (
              <div className="workerDetail">
                {tests.codex.ok ? `Connected (${tests.codex.latency_ms}ms)` : tests.codex.detail}
              </div>
            )}
            <div className="hint">
              Codex signs in with your ChatGPT account through its own CLI — Fusion just detects it.
            </div>
          </div>

          <h3 className="sectionTitle">Fusion cast</h3>
          <div className="castGrid">
            <div className="castRow">
              <span className="castLabel">Panel</span>
              <div className="chipRow">
                {workers.map((w) => (
                  <button
                    key={w.id}
                    className={`chip${draft.panel.includes(w.id) ? ' selected' : ''}${
                      isReady(w.id) ? '' : ' unavailable'
                    }`}
                    onClick={() => togglePanel(w.id)}
                    title={isReady(w.id) ? undefined : `${w.name} has no credential yet`}
                  >
                    {castLabel(w)}
                    {!isReady(w.id) && <span className="chipWarn">⚠</span>}
                  </button>
                ))}
              </div>
            </div>
            <div className="castRow">
              <span className="castLabel">Judge</span>
              <select
                className="select"
                value={draft.judge ?? ''}
                onChange={(e) => setDraft((d) => ({ ...d, judge: e.target.value || null }))}
              >
                <option value="">No judge</option>
                {workers.map((w) => (
                  <option key={w.id} value={w.id}>
                    {optionLabel(w)}
                  </option>
                ))}
              </select>
            </div>
            <div className="castRow">
              <span className="castLabel">Synthesizer</span>
              <select
                className="select"
                value={draft.synth}
                onChange={(e) => setDraft((d) => ({ ...d, synth: e.target.value }))}
              >
                {workers.map((w) => (
                  <option key={w.id} value={w.id}>
                    {optionLabel(w)}
                  </option>
                ))}
              </select>
            </div>
            <div className="castRow">
              <span className="castLabel">Solo chat uses</span>
              <select
                className="select"
                value={draft.chat_worker}
                onChange={(e) => setDraft((d) => ({ ...d, chat_worker: e.target.value }))}
              >
                {workers.map((w) => (
                  <option key={w.id} value={w.id}>
                    {optionLabel(w)}
                  </option>
                ))}
              </select>
            </div>
          </div>
          <div className="hint">
            More panelists means a slower turn — every reply waits for the whole panel. Judge and
            synthesizer can be the same worker.
          </div>
          {draft.panel.length === 0 && (
            <div className="errorLine">Select at least one panelist before saving.</div>
          )}

          <h3 className="sectionTitle">Models</h3>
          <div className="castGrid">
            {workers
              .filter((w) => w.default_model)
              .map((w) => {
                const current = draft.models[w.id] || w.default_model
                const options = modelOptions[PROVIDER_FOR[w.id]] ?? []
                const list = options.includes(current) ? options : [current, ...options]
                return (
                  <div className="castRow" key={w.id}>
                    <span className="castLabel">{w.name}</span>
                    <select
                      className="select"
                      value={current}
                      onChange={(e) =>
                        setDraft((d) => ({ ...d, models: { ...d.models, [w.id]: e.target.value } }))
                      }
                    >
                      {list.map((m) => (
                        <option key={m} value={m}>
                          {m}
                        </option>
                      ))}
                    </select>
                  </div>
                )
              })}
          </div>
          <div className="hint">
            The NVIDIA slot lists come live from your key — pick the exact entry the key can see,
            and swap a slot when NVIDIA retires a model. Claude and MiniMax are curated; a
            provider upgrade is a dropdown change, not a code change.
          </div>

          <h3 className="sectionTitle">Help &amp; data</h3>
          <div className="workerCard">
            <div className="workerRow">
              <span className="workerName">Product tour</span>
              <span className="workerDetail">Replay the guided walkthrough of the app.</span>
              <button className="btn btnGlass btnSmall" onClick={onReplayTour}>
                Replay tutorial
              </button>
            </div>
            <div className="hint">
              Your conversations live in a local SQLite database under
              <code> %APPDATA%\app.fusion.chat</code>. API keys are stored in the Windows
              Credential Manager under the service name <code>fusion-app</code> — never in a file
              inside this app.
            </div>
          </div>
          <div className="workerCard">
            <div className="workerRow">
              <span className="workerName">Stored credentials</span>
              <span className="workerDetail">
                Uninstalling Windows apps does not clear the Credential Manager — remove your keys
                here.
              </span>
              <button
                className={`btn btnSmall ${confirmPurge ? 'btnStop' : 'btnGlass'}`}
                onClick={async () => {
                  if (!confirmPurge) {
                    setConfirmPurge(true)
                    return
                  }
                  setConfirmPurge(false)
                  await api.clearAllSecrets().catch(() => {})
                  refreshSecrets()
                }}
              >
                {confirmPurge ? 'Really remove all?' : 'Remove all keys'}
              </button>
            </div>
          </div>
          {actionError && <div className="errorLine">{actionError}</div>}
        </div>
        <div className="modalFoot">
          <button className="btn btnGlass" onClick={onClose}>
            Cancel
          </button>
          <button
            className="btn btnPrimary"
            disabled={saving || draft.panel.length === 0}
            onClick={async () => {
              try {
                setSaving(true)
                setActionError(null)
                await onSave(draft)
              } catch (e) {
                setActionError(String(e))
              } finally {
                setSaving(false)
              }
            }}
          >
            {saving ? 'Saving…' : 'Save'}
          </button>
        </div>
      </div>
    </div>
  )
}

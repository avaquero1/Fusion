import { useEffect, useState } from 'react'
import { api, workerName } from '../lib/api'
import { KEY_CARDS } from '../lib/providers'

// First-run setup. Asks for the minimum needed to send a message — one working
// connection — and nothing else. Every field is skippable: the app opens with
// unavailable features clearly disabled rather than blocking on credentials.

interface Props {
  onDone: () => void
}

type Status = { kind: 'idle' } | { kind: 'saving' } | { kind: 'ok'; detail: string } | { kind: 'error'; detail: string }

export function SetupWizard({ onDone }: Props) {
  const [step, setStep] = useState(0)
  const [secrets, setSecrets] = useState<Record<string, boolean>>({})
  const [ready, setReady] = useState<Record<string, boolean>>({})
  const [values, setValues] = useState<Record<string, string>>({})
  const [status, setStatus] = useState<Record<string, Status>>({})

  const refresh = async () => {
    const [s, r] = await Promise.all([api.secretStatus(), api.readiness()])
    setSecrets(s)
    setReady(r.ready)
  }

  useEffect(() => {
    refresh().catch(() => {})
  }, [])

  // Readiness is credential-presence only, so a key that failed its probe
  // would otherwise be summarised as "can answer right now". Exclude those.
  const failedWorkers = new Set(
    KEY_CARDS.filter((c) => status[c.account]?.kind === 'error').flatMap((c) => c.workers)
  )
  const workingWorkers = Object.entries(ready)
    .filter(([id, ok]) => ok && !failedWorkers.has(id))
    .map(([id]) => id)
  const anyReady = workingWorkers.length > 0

  // Save the key, then prove it works with a real one-shot request before
  // calling this connection good. Every worker the credential unlocks is
  // probed, not just the first: an NVIDIA key can be entitled to one model
  // and not the other, and reporting both as connected would be a lie.
  const saveAndTest = async (account: string, workers: string[]) => {
    const value = values[account]?.trim()
    if (!value) return
    setStatus((s) => ({ ...s, [account]: { kind: 'saving' } }))
    try {
      await api.setSecret(account, value)
      const results = await Promise.all(workers.map((w) => api.testWorker(w)))
      const failed = results
        .map((r, i) => ({ r, worker: workers[i] }))
        .filter(({ r }) => !r.ok)
      if (failed.length === 0) {
        const slowest = Math.max(...results.map((r) => r.latency_ms ?? 0))
        setValues((v) => ({ ...v, [account]: '' }))
        setStatus((s) => ({
          ...s,
          [account]: { kind: 'ok', detail: `Connected in ${slowest}ms` }
        }))
      } else {
        setStatus((s) => ({
          ...s,
          [account]: {
            kind: 'error',
            detail: failed.map((f) => `${workerName(f.worker)}: ${f.r.detail}`).join(' · ')
          }
        }))
      }
    } catch (e) {
      setStatus((s) => ({ ...s, [account]: { kind: 'error', detail: String(e) } }))
    }
    refresh().catch(() => {})
  }

  const removeKey = async (account: string) => {
    await api.clearSecret(account).catch(() => {})
    setStatus((s) => ({ ...s, [account]: { kind: 'idle' } }))
    refresh().catch(() => {})
  }

  return (
    <div className="overlay wizardOverlay">
      <div className="modal wizard">
        <div className="wizardHead">
          <span className="wizardGlyph">✦</span>
          <div>
            <h2 className="modalTitle">Welcome to Fusion</h2>
            <div className="wizardSteps">
              {['Welcome', 'Connect', 'Ready'].map((label, i) => (
                <span key={label} className={`wizardStep${i === step ? ' on' : ''}${i < step ? ' done' : ''}`}>
                  {label}
                </span>
              ))}
            </div>
          </div>
        </div>

        <div className="modalScroll">
          {step === 0 && (
            <div className="wizardIntro">
              <p>
                Fusion is a brainstorming chat app with one twist: instead of a single model
                answering, a <strong>panel</strong> of models can draft in parallel, a{' '}
                <strong>judge</strong> compares those drafts, and a <strong>synthesizer</strong>{' '}
                writes the one best reply. You see a single answer — the workings are there if you
                want them.
              </p>
              <p>
                Everything stays on this machine: conversations go into a local database, and API
                keys go into the Windows Credential Manager — never into a file in this app.
              </p>
              <p className="hint">
                Next you can connect one or more providers. You need at least one to send a
                message, and you can always do it later in Settings.
              </p>
            </div>
          )}

          {step === 1 && (
            <>
              <p className="hint wizardLead">
                Connect at least one provider. Keys are validated with a real request before they
                count as connected.
              </p>

              {KEY_CARDS.map((card) => {
                const saved = secrets[card.account] ?? false
                const ambient = card.account === 'claude' && (secrets.claude_ambient ?? false)
                const state = status[card.account] ?? { kind: 'idle' }
                // A key that failed its probe is stored but NOT connected —
                // the dot and the wording must not claim otherwise.
                const failed = state.kind === 'error'
                const connected = state.kind === 'ok' || ((saved || ambient) && !failed)
                return (
                  <div className="workerCard" key={card.account}>
                    <div className="workerRow">
                      <span className={`dot ${failed ? 'bad' : connected ? 'good' : ''}`} />
                      <span className="workerName">{card.label}</span>
                      <span className="workerDetail">
                        {state.kind === 'ok'
                          ? state.detail
                          : failed
                            ? 'Saved, but not working yet'
                            : saved
                              ? 'Key saved'
                              : ambient
                                ? 'Using your local Claude Code sign-in'
                                : `Unlocks ${card.workers.map(workerName).join(' + ')}`}
                      </span>
                      {saved && (
                        <button
                          className="btn btnGlass btnSmall"
                          onClick={() => removeKey(card.account)}
                        >
                          Remove
                        </button>
                      )}
                    </div>
                    {state.kind === 'error' && (
                      <div className="wizardError">
                        Could not connect — {state.detail}
                      </div>
                    )}
                    <div className="keyRow">
                      <input
                        className="keyInput"
                        type="password"
                        placeholder={saved ? 'Replace key…' : 'Paste key…'}
                        value={values[card.account] ?? ''}
                        onChange={(e) =>
                          setValues((v) => ({ ...v, [card.account]: e.target.value }))
                        }
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') saveAndTest(card.account, card.workers)
                        }}
                      />
                      <button
                        className="btn btnPrimary btnSmall"
                        disabled={!values[card.account]?.trim() || state.kind === 'saving'}
                        onClick={() => saveAndTest(card.account, card.workers)}
                      >
                        {state.kind === 'saving' ? 'Testing…' : 'Save & test'}
                      </button>
                    </div>
                    {card.source && (
                      <div className="hint hintRow">
                        <span>Get a key: {card.source}</span>
                        {card.url && (
                          <button
                            className="linkBtn"
                            onClick={() => api.openExternal(card.url!).catch(() => {})}
                          >
                            Open page ↗
                          </button>
                        )}
                      </div>
                    )}
                  </div>
                )
              })}

              <div className="workerCard">
                <div className="workerRow">
                  <span className={`dot ${secrets.codex ? 'good' : ''}`} />
                  <span className="workerName">Codex</span>
                  <span className="workerDetail">
                    {secrets.codex
                      ? 'Detected — using your Codex CLI sign-in'
                      : 'Not detected — install the Codex CLI and run `codex login`'}
                  </span>
                </div>
                <div className="hint">
                  Codex and Claude can both sign in through their own CLIs. Fusion just detects
                  them — no key to paste.
                </div>
              </div>
            </>
          )}

          {step === 2 && (
            <div className="wizardIntro">
              {anyReady ? (
                <>
                  <p>
                    <strong>You are ready.</strong> These models are connected and can answer right
                    now:
                  </p>
                  <ul className="wizardList">
                    {workingWorkers.map((id) => (
                      <li key={id}>
                        <span className="dot good" /> {workerName(id)}
                      </li>
                    ))}
                  </ul>
                  {failedWorkers.size > 0 && (
                    <p className="hint">
                      Saved but not working yet:{' '}
                      {[...failedWorkers].map(workerName).join(', ')}. Fix the key in Settings
                      whenever you like.
                    </p>
                  )}
                  <p className="hint">
                    Anything not connected stays visible but disabled, with a link straight to
                    Settings. Turn on <strong>Fuse</strong> when you want the whole panel to answer
                    together.
                  </p>
                </>
              ) : (
                <>
                  <p>
                    <strong>No providers connected yet.</strong> That is fine — Fusion opens
                    normally, and everything that needs a key is clearly marked and disabled until
                    you add one.
                  </p>
                  <p className="hint">
                    Open Settings (the gear, top right) whenever you are ready. Nothing needs
                    reinstalling.
                  </p>
                </>
              )}
            </div>
          )}
        </div>

        <div className="modalFoot wizardFoot">
          <button className="btn btnGlass" onClick={onDone}>
            Skip for now
          </button>
          <div className="wizardNav">
            <button
              className="btn btnGlass"
              onClick={() => setStep((s) => Math.max(0, s - 1))}
              disabled={step === 0}
            >
              Back
            </button>
            {step < 2 ? (
              <button className="btn btnPrimary" onClick={() => setStep((s) => s + 1)}>
                Continue
              </button>
            ) : (
              <button className="btn btnPrimary" onClick={onDone}>
                Start using Fusion
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  )
}

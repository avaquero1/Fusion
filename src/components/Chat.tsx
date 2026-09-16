import { useEffect, useRef, useState } from 'react'
import { api, Message, Readiness, RunDetails, workerName, relativeTime } from '../lib/api'
import { Markdown } from './Markdown'

export interface LiveReply {
  requestId: string
  phase: 'panel' | 'judge' | 'synth' | null
  text: string
  fused: boolean
  warnings: string[]
  startedAt: number
}

interface Props {
  title: string
  messages: Message[]
  live: LiveReply | null
  error: string | null
  fuse: boolean
  readiness: Readiness | null
  onToggleFuse: () => void
  onOpenSettings: () => void
  onSend: (content: string) => void
  onStop: () => void
  draft: string
  onDraft: (v: string) => void
}

const PHASE_WORDS: Record<string, string> = {
  panel: 'Your panel is thinking…',
  judge: 'Weighing the replies…',
  synth: 'Writing the reply…'
}

export function Chat({
  title,
  messages,
  live,
  error,
  fuse,
  readiness,
  onToggleFuse,
  onOpenSettings,
  onSend,
  onStop,
  draft,
  onDraft
}: Props) {
  const scrollRef = useRef<HTMLDivElement>(null)
  const inputRef = useRef<HTMLTextAreaElement>(null)
  const pinnedRef = useRef(true)
  const [, forceTick] = useState(0)

  // Autoscroll only while the reader is at the bottom — never yank them up
  // from re-reading an older message.
  useEffect(() => {
    const el = scrollRef.current
    if (el && pinnedRef.current) el.scrollTop = el.scrollHeight
  }, [messages, live?.text, live?.phase, live?.warnings.length])

  const onScroll = () => {
    const el = scrollRef.current
    if (!el) return
    pinnedRef.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80
  }

  // Elapsed-seconds tick while the panel/judge work (no text streaming yet).
  useEffect(() => {
    if (!live || live.text) return
    const t = setInterval(() => forceTick((n) => n + 1), 1000)
    return () => clearInterval(t)
  }, [live?.requestId, !!live?.text])

  // Composer regains focus when switching chats or when a reply finishes.
  useEffect(() => {
    inputRef.current?.focus()
  }, [title, live === null])

  const busy = live !== null
  const elapsed = live ? Math.max(0, Math.floor((Date.now() - live.startedAt) / 1000)) : 0
  // Sending is gated on the same readiness the backend preflights, so an
  // unusable cast disables the button instead of failing after you press it.
  const gated = readiness !== null && !readiness.can_send
  const missing = readiness?.missing ?? []

  const submit = () => {
    const value = draft.trim()
    if (!value || busy || gated) return
    onSend(value)
  }

  return (
    <section className="panel chatPane">
      <header className="chatHead">
        <h1 className="chatTitle">{title}</h1>
        <div className="headActions">
          <button
            className={`fusePill${fuse ? ' on' : ''}`}
            onClick={onToggleFuse}
            data-tour="chat-fuse"
            title="Fuse replies: every answer comes from your panel, judged and synthesized into one voice"
          >
            ✦ Fuse {fuse ? 'on' : 'off'}
          </button>
          <button
            className="iconBtn"
            onClick={onOpenSettings}
            data-tour="chat-settings"
            title="Settings"
            aria-label="Settings"
          >
            ⚙
          </button>
        </div>
      </header>

      <div className="scroll" ref={scrollRef} onScroll={onScroll}>
        {messages.length === 0 && !live ? (
          <div className="emptyChat">
            <span className="emptyGlyph">✦</span>
            <p>
              Talk the way you would talk to a chat model. Turn on <strong>Fuse</strong> and every
              reply is drafted by your whole panel, weighed by a judge, and written in one voice.
            </p>
          </div>
        ) : (
          <div className="messages">
            {messages.map((m) => (
              <Turn key={m.id} message={m} />
            ))}
            {live && (
              <div className="turn assistant">
                <div className="who">
                  <span>{live.fused ? 'Fusion' : 'Assistant'}</span>
                </div>
                {live.text ? (
                  <div className="bubble streamCursor">
                    <Markdown text={live.text} />
                  </div>
                ) : (
                  <div className="bubble">
                    <span className="phaseLine">
                      <span className="spinner" />
                      {PHASE_WORDS[live.phase ?? 'synth'] ?? 'Thinking…'}
                      <span className="elapsed">{elapsed}s</span>
                    </span>
                  </div>
                )}
                {live.warnings.map((w) => (
                  <div className="warnLine" key={w}>
                    ⚠ {w}
                  </div>
                ))}
              </div>
            )}
          </div>
        )}
        {/* Outside the empty-state branch on purpose: a failure on the very
            first message of a new chat leaves no messages and no live reply,
            and an error rendered inside `.messages` would never be seen. */}
        {error && <div className="errorLine">{error}</div>}
      </div>

      {gated && (
        <div className="gateBar" role="status">
          <span className="gateIcon">⚠</span>
          <span className="gateText">
            <strong>{missing.join(', ')}</strong> {missing.length === 1 ? 'is' : 'are'} not
            connected
            {fuse
              ? ' — a fused reply needs every member of the panel, judge and synthesizer.'
              : ' — connect it to start chatting.'}
          </span>
          <button className="btn btnPrimary btnSmall" onClick={onOpenSettings}>
            Open Settings
          </button>
        </div>
      )}

      <div className="composer" data-tour="chat-composer">
        <textarea
          ref={inputRef}
          className="input"
          placeholder="Type here"
          value={draft}
          rows={1}
          maxLength={50_000}
          onChange={(e) => {
            onDraft(e.target.value)
            const el = e.target
            el.style.height = 'auto'
            el.style.height = Math.min(el.scrollHeight, 140) + 'px'
          }}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey) {
              e.preventDefault()
              submit()
            }
          }}
        />
        {busy ? (
          <button className="btn btnStop" onClick={onStop}>
            Stop
          </button>
        ) : (
          <button
            className="btn btnPrimary"
            onClick={submit}
            disabled={!draft.trim() || gated}
            title={gated ? `Not connected: ${missing.join(', ')}` : undefined}
          >
            Send
          </button>
        )}
      </div>
    </section>
  )
}

function CopyButton({ text }: { text: string }) {
  const [copied, setCopied] = useState(false)
  const [copyFailed, setCopyFailed] = useState(false)
  return (
    <button
      className="copyBtn"
      title="Copy reply"
      onClick={() => {
        navigator.clipboard
          .writeText(text)
          .then(() => {
            setCopyFailed(false)
            setCopied(true)
            setTimeout(() => setCopied(false), 1500)
          })
          .catch(() => {
            setCopyFailed(true)
            setTimeout(() => setCopyFailed(false), 1500)
          })
      }}
    >
      {copyFailed ? 'copy failed' : copied ? '✓ copied' : '⧉ copy'}
    </button>
  )
}

function Turn({ message }: { message: Message }) {
  const isUser = message.role === 'user'
  const [run, setRun] = useState<RunDetails | null>(null)
  const [runError, setRunError] = useState<string | null>(null)
  const fused = message.worker_id === 'fusion'

  // Eager fetch: a diminished panel must be visible without expanding anything.
  useEffect(() => {
    if (fused && message.id > 0) {
      api
        .getRun(message.id)
        .then(setRun)
        .catch((e) => setRunError(String(e)))
    }
  }, [fused, message.id])

  const warnings: string[] = []
  if (run) {
    for (const p of run.panel.filter((p) => !p.ok)) {
      warnings.push(`${workerName(p.worker)} was NOT part of this reply — ${p.error ?? 'failed'}`)
    }
    if (run.judge_worker && !run.judge_analysis) {
      warnings.push(`The judge (${workerName(run.judge_worker)}) failed — drafts went to the synthesizer unweighed`)
    }
  }

  return (
    <div className={`turn ${isUser ? 'user' : 'assistant'}`}>
      <div className="who">
        <span>{isUser ? 'You' : workerName(message.worker_id)}</span>
        <span className="time">{relativeTime(message.created_at)}</span>
        {!isUser && <CopyButton text={message.content} />}
      </div>
      <div className="bubble">
        {isUser ? message.content : <Markdown text={message.content} />}
      </div>
      {warnings.map((w) => (
        <div className="warnLine" key={w}>
          ⚠ {w}
        </div>
      ))}
      {fused && (
        <details className="runDetails">
          <summary>⚙ run details</summary>
          {run ? (
            <>
              {run.drafts.map((d) => (
                <details className="runAcc" key={d.worker}>
                  <summary>Draft — {workerName(d.worker)}</summary>
                  <div className="runSection">
                    <Markdown text={d.text} />
                  </div>
                </details>
              ))}
              {run.panel
                .filter((p) => !p.ok)
                .map((p) => (
                  <details className="runAcc failed" key={p.worker}>
                    <summary>Failed — {workerName(p.worker)}</summary>
                    <div className="runSection">{p.error ?? 'unknown error'}</div>
                  </details>
                ))}
              {run.judge_analysis && (
                <details className="runAcc">
                  <summary>Judge — {workerName(run.judge_worker)}</summary>
                  <div className="runSection">
                    <Markdown text={run.judge_analysis} />
                  </div>
                </details>
              )}
              <div className="runMeta">Synthesized by {workerName(run.synth_worker)}</div>
            </>
          ) : (
            <div className="runMeta">{runError ?? 'Loading…'}</div>
          )}
        </details>
      )}
    </div>
  )
}

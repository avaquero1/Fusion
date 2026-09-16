import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react'

// Guided product tour: a dimming overlay with a spotlight cut out around the
// element being explained, plus a tooltip with Back / Next / Skip. Anchors are
// resolved at runtime from `data-tour` attributes, so a step whose element is
// not currently on screen degrades to a centered card instead of breaking.

export interface TourStep {
  /** Value of the target's data-tour attribute; null renders a centered card. */
  anchor: string | null
  title: string
  body: string
  /** Preferred tooltip side; flipped automatically when it would overflow. */
  placement?: Placement
}

type Placement = 'top' | 'bottom' | 'left' | 'right'

interface Props {
  steps: TourStep[]
  onClose: (completed: boolean) => void
}

const MARGIN = 12
const GAP = 14
const TOOLTIP_W = 320

interface Box {
  top: number
  left: number
  width: number
  height: number
}

function measure(anchor: string | null): Box | null {
  if (!anchor) return null
  const el = document.querySelector<HTMLElement>(`[data-tour="${anchor}"]`)
  if (!el) return null
  const r = el.getBoundingClientRect()
  if (r.width === 0 && r.height === 0) return null
  return { top: r.top, left: r.left, width: r.width, height: r.height }
}

/** Track the anchor's position through scrolling, resizing and re-layout, and
 *  bring an off-screen anchor into view before pointing at it. */
function useAnchorBox(anchor: string | null): Box | null {
  const [box, setBox] = useState<Box | null>(() => measure(anchor))

  useLayoutEffect(() => {
    const update = () => setBox(measure(anchor))

    if (anchor) {
      const el = document.querySelector<HTMLElement>(`[data-tour="${anchor}"]`)
      el?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
    }
    update()

    window.addEventListener('resize', update)
    // Capture phase: the transcript and the conversation list scroll inside
    // their own containers, which do not bubble scroll events.
    window.addEventListener('scroll', update, true)
    const observer = new ResizeObserver(update)
    observer.observe(document.body)
    const el = anchor ? document.querySelector<HTMLElement>(`[data-tour="${anchor}"]`) : null
    if (el) observer.observe(el)

    return () => {
      window.removeEventListener('resize', update)
      window.removeEventListener('scroll', update, true)
      observer.disconnect()
    }
  }, [anchor])

  return box
}

function tooltipPosition(box: Box | null, placement: Placement) {
  const vw = window.innerWidth
  const vh = window.innerHeight
  if (!box) {
    return { top: Math.max(MARGIN, vh / 2 - 120), left: Math.max(MARGIN, vw / 2 - TOOLTIP_W / 2) }
  }

  // Flip to the side with room; estimate height generously so the flip
  // decision does not depend on measuring the tooltip itself.
  const estH = 190
  let side = placement
  if (side === 'bottom' && box.top + box.height + GAP + estH > vh) side = 'top'
  if (side === 'top' && box.top - GAP - estH < 0) side = 'bottom'
  if (side === 'right' && box.left + box.width + GAP + TOOLTIP_W > vw) side = 'left'
  if (side === 'left' && box.left - GAP - TOOLTIP_W < 0) side = 'right'

  let top: number
  let left: number
  switch (side) {
    case 'top':
      top = box.top - GAP - estH
      left = box.left + box.width / 2 - TOOLTIP_W / 2
      break
    case 'left':
      top = box.top + box.height / 2 - estH / 2
      left = box.left - GAP - TOOLTIP_W
      break
    case 'right':
      top = box.top + box.height / 2 - estH / 2
      left = box.left + box.width + GAP
      break
    default:
      top = box.top + box.height + GAP
      left = box.left + box.width / 2 - TOOLTIP_W / 2
  }

  return {
    top: Math.min(Math.max(MARGIN, top), Math.max(MARGIN, vh - estH - MARGIN)),
    left: Math.min(Math.max(MARGIN, left), Math.max(MARGIN, vw - TOOLTIP_W - MARGIN))
  }
}

export function Tour({ steps, onClose }: Props) {
  const [index, setIndex] = useState(0)
  const step = steps[index]
  const box = useAnchorBox(step?.anchor ?? null)
  const cardRef = useRef<HTMLDivElement>(null)

  const last = index === steps.length - 1
  const next = useCallback(() => {
    if (last) onClose(true)
    else setIndex((i) => Math.min(i + 1, steps.length - 1))
  }, [last, onClose, steps.length])
  const back = useCallback(() => setIndex((i) => Math.max(0, i - 1)), [])

  // Keyboard: Escape skips, arrows/Enter navigate, Tab stays inside the card
  // so focus cannot wander into the dimmed app behind the tour.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // The spotlight lets clicks through, so the composer can still hold
      // focus during a tour. Never steal typing keys from a text field.
      const target = e.target as HTMLElement | null
      const editing =
        target?.tagName === 'INPUT' ||
        target?.tagName === 'TEXTAREA' ||
        target?.isContentEditable === true

      if (e.key === 'Escape') {
        e.preventDefault()
        onClose(false)
      } else if (!editing && (e.key === 'ArrowRight' || e.key === 'Enter')) {
        e.preventDefault()
        next()
      } else if (!editing && e.key === 'ArrowLeft') {
        e.preventDefault()
        back()
      } else if (e.key === 'Tab') {
        const focusable = cardRef.current?.querySelectorAll<HTMLElement>('button:not([disabled])')
        if (!focusable || focusable.length === 0) return
        const first = focusable[0]
        const last = focusable[focusable.length - 1]
        const active = document.activeElement
        const outside = !cardRef.current?.contains(active)
        if (e.shiftKey && (active === first || outside)) {
          e.preventDefault()
          last.focus()
        } else if (!e.shiftKey && (active === last || outside)) {
          e.preventDefault()
          first.focus()
        }
      }
    }
    document.addEventListener('keydown', onKey, true)
    return () => document.removeEventListener('keydown', onKey, true)
  }, [next, back, onClose])

  if (!step) return null

  const pos = tooltipPosition(box, step.placement ?? 'bottom')

  return (
    <div className="tourRoot" role="dialog" aria-modal="true" aria-label="Product tour">
      {box ? (
        <div
          className="tourSpotlight"
          style={{
            top: box.top - 6,
            left: box.left - 6,
            width: box.width + 12,
            height: box.height + 12
          }}
        />
      ) : (
        <div className="tourScrim" />
      )}

      <div
        className="tourCard"
        ref={cardRef}
        style={{ top: pos.top, left: pos.left, width: TOOLTIP_W }}
      >
        {/* Screen readers get the step change announced; the visible counter
            below is aria-hidden so it is not read twice. */}
        <span className="srOnly" aria-live="polite">
          Step {index + 1} of {steps.length}: {step.title}. {step.body}
        </span>
        <div className="tourStepCount" aria-hidden="true">
          Step {index + 1} of {steps.length}
        </div>
        <h3 className="tourTitle">{step.title}</h3>
        <p className="tourBody">{step.body}</p>
        <div className="tourDots" aria-hidden="true">
          {steps.map((_, i) => (
            <span key={i} className={`tourDot${i === index ? ' on' : ''}`} />
          ))}
        </div>
        <div className="tourActions">
          <button className="btn btnGlass btnSmall tourSkip" onClick={() => onClose(false)}>
            Skip tutorial
          </button>
          <div className="tourNav">
            <button className="btn btnGlass btnSmall" onClick={back} disabled={index === 0}>
              Back
            </button>
            <button className="btn btnPrimary btnSmall" onClick={next} autoFocus>
              {last ? 'Done' : 'Next'}
            </button>
          </div>
        </div>
      </div>
    </div>
  )
}

/** The tour script. Anchors match data-tour attributes in the app shell. */
export const TOUR_STEPS: TourStep[] = [
  {
    anchor: null,
    title: 'Welcome to Fusion',
    body: 'A chat app where a whole panel of models can answer together. This quick tour takes about a minute — you can skip it any time and replay it later from Settings.'
  },
  {
    anchor: 'sidebar-new',
    title: 'Start a conversation',
    body: 'Every chat lives in the sidebar. Create as many as you like — they are saved locally on this machine.',
    placement: 'right'
  },
  {
    anchor: 'chat-composer',
    title: 'Talk normally',
    body: 'Type here and press Enter to send. Shift+Enter adds a new line. While a reply is streaming, the button becomes Stop.',
    placement: 'top'
  },
  {
    anchor: 'chat-fuse',
    title: 'This is the big idea',
    body: 'With Fuse on, your whole panel drafts an answer in parallel, a judge compares the drafts, and a synthesizer writes the single best reply in one voice. You still see just one answer — open “run details” under any fused reply to inspect the drafts.',
    placement: 'bottom'
  },
  {
    anchor: 'chat-settings',
    title: 'Keys, panel and models',
    body: 'Settings is where you connect providers, choose who sits on the panel, pick models — and replay this tutorial.',
    placement: 'bottom'
  },
  {
    anchor: 'sidebar-search',
    title: 'Find anything',
    body: 'Search matches conversation titles and every message inside them. Ctrl+K jumps here from anywhere.',
    placement: 'right'
  },
  {
    anchor: 'sidebar-projects',
    title: 'Group chats into projects',
    body: 'Create a project and drag conversations onto it to keep related work together.',
    placement: 'right'
  },
  {
    anchor: null,
    title: 'You are set',
    body: 'That is the whole app. If a provider is not connected yet, Fusion will tell you and point you at Settings instead of failing mid-reply.'
  }
]

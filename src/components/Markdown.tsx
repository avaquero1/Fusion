import { useMemo } from 'react'
import { marked, Renderer } from 'marked'
import DOMPurify from 'dompurify'

// Fix F3 (three layers, decision Q4):
//  1. Raw HTML in model output is escaped AT RENDER TIME via a custom marked
//     renderer — markdown structure still parses, but literal HTML becomes
//     text. (The original escaped the whole input BEFORE parsing, which
//     double-escaped &, <, > inside code blocks.)
//  2. DOMPurify sanitizes the final HTML against a tag/attribute allowlist,
//     and a hook pins link behaviour (see below).
//  3. A strict CSP in tauri.conf.json backstops both.

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
}

const renderer = new Renderer()
// marked v13+ token-object API; handle string form defensively (SPEC D5).
renderer.html = (token: unknown) => {
  if (typeof token === 'string') return escapeHtml(token)
  const t = token as { text?: string; raw?: string }
  return escapeHtml(t.text ?? t.raw ?? '')
}

// Model output is untrusted. DOMPurify blocks the script vectors; this
// allowlist keeps the rendered surface small — only what Markdown from a chat
// model legitimately produces — so nothing else in the HTML namespace (forms,
// iframes, style, inline handlers) can ever reach the DOM.
const PURIFY_CONFIG = {
  ALLOWED_TAGS: [
    'a',
    'blockquote',
    'br',
    'code',
    'del',
    'em',
    'h1',
    'h2',
    'h3',
    'h4',
    'h5',
    'h6',
    'hr',
    'img',
    'li',
    'ol',
    'p',
    'pre',
    'strong',
    'table',
    'tbody',
    'td',
    'th',
    'thead',
    'tr',
    'ul'
  ],
  ALLOWED_ATTR: ['href', 'title', 'src', 'alt', 'class']
}

/** Only http(s) URLs may load or open; links may also be mailto: or a
 *  same-page #fragment. Anything else (javascript:, data:, file:, relative
 *  paths that would resolve inside the app) is dropped. */
function safeUrl(value: string, image: boolean): boolean {
  const trimmed = value.trim()
  if (!trimmed) return false
  if (!image && trimmed.startsWith('#')) return true
  try {
    const protocol = new URL(trimmed).protocol.toLowerCase()
    return protocol === 'https:' || protocol === 'http:' || (!image && protocol === 'mailto:')
  } catch {
    return false
  }
}

// Registered once at module level. Runs after DOMPurify has applied the
// allowlist, so the attributes it adds survive: every surviving link opens in
// the real browser (target=_blank + noopener/noreferrer keeps the webview's
// window object out of reach), and unsafe href/src schemes are removed. This
// keeps link behaviour predictable no matter what the model emitted.
DOMPurify.addHook('afterSanitizeAttributes', (node) => {
  if (node.tagName === 'A') {
    const href = node.getAttribute('href')
    if (href === null) return
    if (!safeUrl(href, false)) {
      node.removeAttribute('href')
      return
    }
    node.setAttribute('target', '_blank')
    node.setAttribute('rel', 'noopener noreferrer')
  } else if (node.tagName === 'IMG') {
    const src = node.getAttribute('src')
    if (src !== null && !safeUrl(src, true)) node.removeAttribute('src')
  }
})

export function Markdown({ text }: { text: string }) {
  const html = useMemo(() => {
    const parsed = marked.parse(text, { breaks: true, async: false, renderer }) as string
    return DOMPurify.sanitize(parsed, PURIFY_CONFIG)
  }, [text])
  return <div className="md" dangerouslySetInnerHTML={{ __html: html }} />
}

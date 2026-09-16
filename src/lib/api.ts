import { invoke } from '@tauri-apps/api/core'
import { listen, UnlistenFn } from '@tauri-apps/api/event'

export interface Conversation {
  id: number
  title: string
  created_at: number
  updated_at: number
  folder_id: number | null
}

export interface Folder {
  id: number
  name: string
  created_at: number
}

export interface Message {
  id: number
  conversation_id: number
  role: 'user' | 'assistant'
  worker_id: string | null
  content: string
  created_at: number
}

export interface WorkerInfo {
  id: string
  name: string
  needs: string
  default_model: string
}

export interface AppConfig {
  fuse: boolean
  chat_worker: string
  panel: string[]
  judge: string | null
  synth: string
  models: Record<string, string>
}

export interface RunDetails {
  id: number
  message_id: number | null
  panel: { worker: string; ok: boolean; error?: string }[]
  judge_worker: string | null
  synth_worker: string
  drafts: { worker: string; text: string }[]
  judge_analysis: string | null
  status: string
  created_at: number
}

export interface TestResult {
  ok: boolean
  latency_ms: number | null
  detail: string
}

/** Which workers are usable now, and what the configured cast is missing. */
export interface Readiness {
  ready: Record<string, boolean>
  missing_ids: string[]
  missing: string[]
  required: string[]
  can_send: boolean
  any_ready: boolean
}

/** First-run / onboarding flags (persisted separately from AppConfig). */
export interface UiState {
  setup_complete: boolean
  tour_completed: boolean
}

/** Authoritative in-flight run state, for resync on conversation switch. */
export interface LiveSnapshot {
  request_id: string
  fused: boolean
  phase: 'panel' | 'judge' | 'synth' | null
  text: string
  warnings: string[]
  started_at: number
}

export const api = {
  listConversations: () => invoke<Conversation[]>('list_conversations'),
  searchConversations: (query: string) => invoke<Conversation[]>('search_conversations', { query }),
  createConversation: () => invoke<Conversation>('create_conversation'),
  renameConversation: (id: number, title: string) => invoke<void>('rename_conversation', { id, title }),
  deleteConversation: (id: number) => invoke<void>('delete_conversation', { id }),
  listFolders: () => invoke<Folder[]>('list_folders'),
  createFolder: (name: string) => invoke<Folder>('create_folder', { name }),
  renameFolder: (id: number, name: string) => invoke<void>('rename_folder', { id, name }),
  deleteFolder: (id: number) => invoke<void>('delete_folder', { id }),
  setConversationFolder: (conversationId: number, folderId: number | null) =>
    invoke<void>('set_conversation_folder', { conversationId, folderId }),
  getMessages: (conversationId: number) => invoke<Message[]>('get_messages', { conversationId }),
  getRun: (messageId: number) => invoke<RunDetails | null>('get_run', { messageId }),
  getConfig: () => invoke<AppConfig>('get_config'),
  setConfig: (config: AppConfig) => invoke<void>('set_config', { config }),
  listWorkers: () => invoke<WorkerInfo[]>('list_workers'),
  setSecret: (account: string, value: string) => invoke<void>('set_secret', { account, value }),
  clearSecret: (account: string) => invoke<void>('clear_secret', { account }),
  clearAllSecrets: () => invoke<void>('clear_all_secrets'),
  openExternal: (url: string) => invoke<void>('open_external', { url }),
  secretStatus: () => invoke<Record<string, boolean>>('secret_status'),
  listModels: (provider: string) => invoke<string[]>('list_models', { provider }),
  testWorker: (workerId: string) => invoke<TestResult>('test_worker', { workerId }),
  sendMessage: (conversationId: number, content: string, requestId: string) =>
    invoke<string>('send_message', { conversationId, content, requestId }),
  cancelReply: (conversationId: number) => invoke<void>('cancel_reply', { conversationId }),
  liveSnapshot: (conversationId: number) =>
    invoke<LiveSnapshot | null>('live_snapshot', { conversationId }),
  readiness: () => invoke<Readiness>('readiness'),
  getUiState: () => invoke<UiState>('get_ui_state'),
  setUiState: (ui: UiState) => invoke<void>('set_ui_state', { ui })
}

export interface ChatDelta {
  conversation_id: number
  request_id: string
  text: string
}
export interface ChatPhase {
  conversation_id: number
  request_id: string
  phase: 'panel' | 'judge' | 'synth'
}
export interface FusionStage {
  conversation_id: number
  request_id: string
  stage: 'panel' | 'judge' | 'synth'
  worker: string
  status: 'active' | 'done' | 'failed' | 'skipped'
}
export interface ChatDone {
  conversation_id: number
  request_id: string
  message: Message
  user_message: Message
}
export interface ChatError {
  conversation_id: number
  request_id: string
  message: string
}
export interface ChatCancelled {
  conversation_id: number
  request_id: string
}

export function onEvent<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  return listen<T>(event, (e) => handler(e.payload))
}

export const WORKER_NAMES: Record<string, string> = {
  claude: 'Claude',
  codex: 'Codex',
  minimax: 'MiniMax M3',
  kimi: 'NVIDIA slot 1',
  glm: 'NVIDIA slot 2',
  fusion: 'Fusion'
}

export function workerName(id: string | null): string {
  if (!id) return 'Assistant'
  return WORKER_NAMES[id] ?? id
}

/** "moonshotai/kimi-k3" -> "kimi-k3": the model without its publisher prefix. */
export function shortModel(model: string): string {
  const slash = model.lastIndexOf('/')
  return slash >= 0 ? model.slice(slash + 1) : model
}

export function relativeTime(ms: number): string {
  const diff = Date.now() - ms
  const min = Math.floor(diff / 60000)
  if (min < 1) return 'just now'
  if (min < 60) return `${min}m ago`
  const hr = Math.floor(min / 60)
  if (hr < 24) return `${hr}h ago`
  const d = Math.floor(hr / 24)
  if (d === 1) return 'yesterday'
  if (d < 7) return `${d}d ago`
  return new Date(ms).toLocaleDateString()
}

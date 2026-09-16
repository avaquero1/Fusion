// Provider/credential metadata shared by the first-run wizard and Settings,
// so the two can never describe the same key differently.

export interface KeyCardSpec {
  /** Keystore account name. */
  account: string
  label: string
  hint: string
  /** Worker ids this credential unlocks. */
  workers: string[]
  /** Where a user goes to obtain the key (shown in the wizard). */
  source?: string
  /** Sign-up page opened in the real browser. Must be on the backend's
   *  ALLOWED_LINKS list in commands.rs. */
  url?: string
}

export const KEY_CARDS: KeyCardSpec[] = [
  {
    account: 'claude',
    label: 'Claude',
    hint: 'Connects through your local Claude Code sign-in automatically. Pasting a `claude setup-token` token (sk-ant-oat…) or Console key (sk-ant-api…) switches to the direct API with live streaming.',
    workers: ['claude'],
    source: 'console.anthropic.com — or run `claude setup-token` if you have the Claude Code CLI',
    url: 'https://console.anthropic.com/settings/keys'
  },
  {
    account: 'minimax',
    label: 'MiniMax',
    hint: 'API key from platform.minimax.io — used for MiniMax M3.',
    workers: ['minimax'],
    source: 'platform.minimax.io',
    url: 'https://platform.minimax.io'
  },
  {
    account: 'nvidia',
    label: 'NVIDIA (build.nvidia.com)',
    hint: 'One nvapi-… key covers every model on build.nvidia.com, free tier included. It powers two NVIDIA slots — pick which model fills each slot under Models, and swap them whenever the catalog changes.',
    workers: ['kimi', 'glm'],
    source:
      'build.nvidia.com — open the model page while signed in and generate the key from there',
    url: 'https://build.nvidia.com'
  }
]

/** Which provider list backs each worker's model dropdown. */
export const PROVIDER_FOR: Record<string, string> = {
  claude: 'claude',
  minimax: 'minimax',
  kimi: 'nvidia',
  glm: 'nvidia'
}

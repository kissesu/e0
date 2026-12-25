import { contextBridge, ipcRenderer } from 'electron'
let port: MessagePort | undefined
let notify: ((event: unknown) => void) | undefined
ipcRenderer.on('stream-state', (_, state) => {
  port?.close()
  port = undefined
  notify?.({ state })
})
ipcRenderer.on('updates', (e) => {
  port?.close()
  const next = e.ports[0]
  port = next
  next.onmessage = (ev) => {
    if (port === next) notify?.(ev.data)
  }
  next.start()
})
const actions = [
  'reserveSubmission',
  'ackSubmission',
  'edit',
  'domain',
  'role',
  'skill',
  'checkAcceptance',
  'botModel',
  'turnEvents',
  'history',
  'ask',
  'checkQuota',
  'interrupt',
  'project',
  'projects',
  'installation',
  'watch',
  'nextBatch',
  'ackBoard',
  'create',
  'read',
  'ready',
  'reopen',
  'note',
  'goal',
  'reviewGoal',
  'revokeGoal',
  'remember',
  'memoryPolicy',
  'memorySearch',
  'lesson',
  'maintenance',
  'correct',
  'forget',
  'finding',
  'adopt',
  'dismiss',
  'pause',
  'bot',
  'bindRepository',
  'unbindRepository',
  'checks',
  'saveCheck',
  'removeCheck',
  'runCheck',
  'cancelCheck',
  'prepareTask',
  'reviewTask',
  'executeTask',
  'retryCleanup',
  'evidence',
  'settings',
  'accounts',
  'cancelAccounts',
  'loginCodex',
  'rewind',
  'setPreference',
  'profile',
  'reviseQuestion',
  'cancel',
  'draft',
  'saveDraft',
] as const
const api = Object.fromEntries(
  actions.map((cmd) => [
    cmd,
    (p: string, v: object = {}, r = crypto.randomUUID()) => {
      if (
        typeof p !== 'string' ||
        typeof r !== 'string' ||
        !v ||
        Array.isArray(v) ||
        typeof v !== 'object'
      )
        throw Error('参数无效')
      return ipcRenderer.invoke('e0', cmd, p, v, r)
    },
  ]),
)
let chatListener: ((event: unknown) => void) | undefined
ipcRenderer.on('chat-event', (_, event) => chatListener?.(event))
contextBridge.exposeInMainWorld('e0chat', {
  call: (op: string, project: string, arg: object = {}) => ipcRenderer.invoke('chat', op, project, arg),
  onEvent: (fn: typeof chatListener) => {
    chatListener = fn
  },
})
contextBridge.exposeInMainWorld('e0backup', {
  call: (op: string, name?: string) => ipcRenderer.invoke('backup', op, name),
})
contextBridge.exposeInMainWorld('e0', {
  ...api,
  onChange: (fn: typeof notify) => {
    notify = fn
  },
})

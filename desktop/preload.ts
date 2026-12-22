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
  'sessions',
  'openSession',
  'stagePart',
  'queueMessage',
  'turnEvents',
  'sessionHistory',
  'messageReceipt',
  'readPart',
  'editMessage',
  'cancelMessage',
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
  'vision',
  'recurrence',
  'adopt',
  'dismiss',
  'pilot',
  'pause',
  'bot',
  'bindRepository',
  'unbindRepository',
  'prepareTask',
  'reviewTask',
  'executeTask',
  'run',
  'permit',
  'approve',
  'mergeOnly',
  'accept',
  'retryCleanup',
  'evidence',
  'actions',
  'actionRule',
  'settings',
  'accounts',
  'cancelAccounts',
  'loginCodex',
  'rewind',
  'setPreference',
  'macStatus',
  'profile',
  'reviseQuestion',
  'reject',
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
contextBridge.exposeInMainWorld('e0', {
  ...api,
  onChange: (fn: typeof notify) => {
    notify = fn
  },
})

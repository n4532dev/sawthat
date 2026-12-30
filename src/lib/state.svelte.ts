import { listen } from '@tauri-apps/api/event'
import { api, type Account, type ExportState, type Item, type Login, type NewVersion, type Service, type Settings, type Status, type Upload } from './api'

interface Notice {
  id: number
  text: string
  action?: { label: string; run: () => void }
}

export const app = $state({
  tab: 'library' as 'library' | 'settings',
  open: null as string | null,
  ready: false,
  items: [] as Item[],
  settings: null as Settings | null,
  status: null as Status | null,
  exports: [] as ExportState[],
  uploads: [] as Upload[],
  accounts: [] as Account[],
  logins: [] as Login[],
  notices: [] as Notice[],
  update: null as NewVersion | null,
  askUpdate: false,
  askClose: false,
  updating: null as number | null,
})

let nextNotice = 0

export function notify(text: string, action?: Notice['action']) {
  const id = nextNotice++
  app.notices.push({ id, text, action })
  setTimeout(() => dismiss(id), action ? 7000 : 4000)
}

export function dismiss(id: number) {
  app.notices = app.notices.filter((n) => n.id !== id)
}

export async function attempt(work: Promise<unknown>) {
  try {
    await work
    return true
  } catch (e) {
    notify(String(e))
    return false
  }
}

async function loadLibrary() {
  app.items = await api.library()
}

export async function loadAccounts() {
  app.accounts = await api.accounts()
}

export async function loadLogins() {
  app.logins = await api.logins()
}

export const connected = () => app.accounts.filter((a) => a.connected).map((a) => a.service)

export function uploadTarget(): Service | null {
  const services = connected()
  const chosen = app.settings?.uploading.to
  return chosen && services.includes(chosen) ? chosen : (services[0] ?? null)
}

export function upload(ids: string[], service = uploadTarget()) {
  if (service) attempt(api.upload(ids, service, app.settings!.uploading.deleteAfter))
}

export async function checkUpdate() {
  app.update = await api.checkUpdate()
  return app.update
}

async function lookForUpdate() {
  if (app.askUpdate || app.updating !== null) return
  const found = await checkUpdate().catch(() => null)
  app.askUpdate = !!found && !found.postponed
}

export function postponeUpdate() {
  app.askUpdate = false
  api.postponeUpdate()
}

export async function installUpdate() {
  app.askUpdate = true
  app.updating = 0
  const started = await attempt(api.installUpdate())
  if (started) return
  app.updating = null
  app.askUpdate = false
}

let saveTimer = 0

export function saveSettings() {
  clearTimeout(saveTimer)
  saveTimer = window.setTimeout(() => {
    if (app.settings) attempt(api.saveSettings($state.snapshot(app.settings)))
    saveTimer = 0
  }, 200)
}

export async function start() {
  await Promise.all([
    listen<Status>('status', (e) => {
      app.status = e.payload
    }),
    listen('close-asked', () => {
      app.askClose = true
    }),
    listen('library', loadLibrary),
    listen<Settings>('settings', (e) => {
      if (!saveTimer) app.settings = e.payload
    }),
    listen<number>('update', (e) => {
      app.updating = e.payload
    }),
    listen<Upload[]>('uploads', (e) => {
      for (const { id, title, state, error } of e.payload) {
        const before = app.uploads.find((u) => u.id === id)
        if (state === 'failed' && before && before.state !== 'failed') notify(`${title} was not uploaded: ${error}`)
      }
      app.uploads = e.payload
    }),
    listen<ExportState>('export', (e) => {
      const state = e.payload
      app.exports = app.exports.filter((x) => x.job !== state.job)
      if (!state.done) app.exports.push(state)
      else if (state.item) notify(`exported ${state.title}`, { label: 'show file', run: () => api.reveal(state.item!) })
      else if (state.error !== 'cancelled') notify(`export failed: ${state.error}`)
    }),
  ])
  const [status, settings, uploads] = await Promise.all([api.status(), api.settings(), api.uploads(), loadLibrary(), loadAccounts(), loadLogins()])
  app.status = status
  app.settings = settings
  app.uploads = uploads
  app.ready = true
  lookForUpdate()
  setInterval(lookForUpdate, 4 * 3600 * 1000)
}

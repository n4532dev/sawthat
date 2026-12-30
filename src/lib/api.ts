import { convertFileSrc, invoke } from '@tauri-apps/api/core'

export type AutoStart = 'off' | 'gameLaunch' | 'gameDetected' | 'sawthatLaunch'
export type Keep = 'full' | 'firstHalf' | 'secondHalf'
export type Sound = 'saved' | 'on' | 'off'
export type ShortcutPlace = 'programs' | 'desktop'
export type Link = 'github' | 'website'
export type SourceKind = 'game' | 'defaultOutput' | 'defaultInput' | 'output' | 'input' | 'app'

export interface Filters {
  channels: 'stereo' | 'mono' | 'left' | 'right'
  lowCut: boolean
  echo: boolean
  echoDevice: string
  noise: 'off' | 'light' | 'medium' | 'strong' | 'voice'
  gate: boolean
  gateLevel: number
  gain: number
  autoGain: boolean
  compressor: 'off' | 'light' | 'medium' | 'strong'
  offset: number
}

export interface Source {
  kind: SourceKind
  id: string
  name: string
  volume: number
  filters: Filters
}

export interface Level {
  output: number
  gate: number
}

export interface Track {
  name: string
  volume: number
  sources: Source[]
}

export interface Audio {
  separate: boolean
  tracks: Track[]
}

export interface Capture {
  area: 'game' | 'display'
  display: string
  height: number
  fps: number
  codec: string
  useGpu: boolean
  bitrate: number
  cursor: boolean
}

export interface GameRule {
  name: string
  record: boolean
  clip: boolean
  keep: Keep | null
  added: boolean
  blacklisted: boolean
}

export type Platform = 'twitch' | 'youtube' | 'kick' | 'tiktok' | 'facebook' | 'instagram' | 'x' | 'rumble' | 'custom'

export interface Channel {
  id: string
  platform: Platform
  name: string
  server: string
  enabled: boolean
}

export type Service = 'google' | 'dropbox' | 'webdav' | 's3'

export interface Account {
  service: Service
  connected: boolean
  available: boolean
  detail: string
}

export interface Upload {
  id: string
  item: string
  title: string
  service: Service
  state: 'waiting' | 'uploading' | 'failed'
  progress: number
  error: string | null
}

export interface Outlet {
  id: string
  name: string
  phase: 'connecting' | 'live' | 'retrying'
  error: string | null
  kbps: number
  dropped: number
}

export interface Settings {
  general: {
    folder: string
    startWithWindows: boolean
    startHidden: boolean
    closeToTray: boolean
    notifications: boolean
    sounds: boolean
    soundVolume: number
    customSounds: Record<Sound, string>
  }
  recording: {
    enabled: boolean
    autoStart: AutoStart
    keep: Keep
    capture: Capture
    audio: Audio
    toggleKey: string
    startKey: string
  }
  clipping: {
    enabled: boolean
    autoStart: AutoStart
    length: number
    onDisk: boolean
    capture: Capture
    audio: Audio
    toggleKey: string
    saveKey: string
  }
  streaming: {
    channels: Channel[]
    tall: boolean
    capture: Capture
    audio: Audio
    startKey: string
  }
  uploading: {
    to: Service | null
    clips: boolean
    recordings: boolean
    exports: boolean
    deleteAfter: boolean
    waitForGame: boolean
  }
  games: Record<string, GameRule>
}

export interface Status {
  game: string | null
  gameExe: string | null
  recording: boolean
  recordingSince: number
  recordingEnabled: boolean
  clipping: boolean
  clippingEnabled: boolean
  clipLength: number
  streaming: boolean
  streamingSince: number
  outlets: Outlet[]
  saving: number
  error: string | null
}

export interface Item {
  id: string
  kind: 'recording' | 'clip'
  path: string
  title: string
  game: string
  created: number
  duration: number
  width: number
  height: number
  fps: number
  size: number
  favorite: boolean
  tracks: string[]
  edit?: Edit
  uploads?: Partial<Record<Service, string>>
  thumb: string
  strip: string
}

export interface Crop {
  x: number
  y: number
  w: number
  h: number
}

type Direction = 'left' | 'right' | 'up' | 'down'
export type TransitionKind =
  | 'fade'
  | 'fadeblack'
  | 'fadewhite'
  | `${'slide' | 'wipe' | 'smooth' | 'cover' | 'reveal'}${Direction}`
  | 'zoomin'
  | 'circleopen'
  | 'circleclose'
  | 'vertopen'
  | 'vertclose'
  | 'horzopen'
  | 'horzclose'
  | 'radial'

export interface Transition {
  kind: TransitionKind
  duration: number
}

export type OverlayKind = 'text' | 'image' | 'box' | 'circle' | 'arrow' | 'blur'
export type TextStyle = 'plain' | 'shadow' | 'outline' | 'label'

export interface Overlay {
  kind: OverlayKind
  start: number
  end: number
  x: number
  y: number
  w: number
  h: number
  angle: number
  opacity: number
  fade: number
  color: string
  text: string
  font: Font
  style: TextStyle
  filled: boolean
  thickness: number
  strength: number
  path: string
}

export interface Edit {
  segments: [number, number][]
  crop: Crop | null
  volumes: number[]
  transitions: (Transition | null)[]
  overlays: Overlay[]
}

export interface RenderedOverlay {
  start: number
  end: number
  fade: number
  x: number
  y: number
  w: number
  h: number
  blur: number
  image: string | null
}

export interface EditorTrack {
  name: string
  audio: string | null
  peaks: string
}

export interface InstalledGame {
  key: string
  name: string
  launcher: string
}

export interface Font {
  name: string
  family: string
  weight: number
  stretch: number
  italic: boolean
}

export interface Named {
  id: string
  name: string
}

export interface Devices {
  outputs: Named[]
  inputs: Named[]
  apps: Named[]
}

export interface Display extends Named {
  width: number
  height: number
  refresh: number
  primary: boolean
}

export type Shortcuts = Record<ShortcutPlace, boolean>

export interface NewVersion {
  version: string
  postponed: boolean
}

export interface ExportRequest extends Omit<Edit, 'overlays'> {
  overlays: RenderedOverlay[]
  id: string
  title: string
  height: number
  separate: boolean
  maxSize: number
}

export interface ExportState {
  job: string
  title: string
  progress: number
  done: boolean
  error: string | null
  item: string | null
}

export const stripFrames = 24

export const fileUrl = convertFileSrc

export const api = {
  status: () => invoke<Status>('get_status'),
  settings: () => invoke<Settings>('get_settings'),
  saveSettings: (settings: Settings) => invoke('set_settings', { settings }),
  library: () => invoke<Item[]>('get_library'),
  updateItem: (id: string, change: { title?: string; favorite?: boolean; edit?: Edit | false }) => invoke('update_item', { id, change }),
  deleteItems: (ids: string[]) => invoke('delete_items', { ids }),
  openEditor: (id: string) => invoke<EditorTrack[]>('open_editor', { id }),
  closeEditor: () => invoke('close_editor'),
  importImage: (id: string, path: string) => invoke<string>('import_image', { id, path }),
  exportVideo: (request: ExportRequest) => invoke<string>('export_video', { export: request }),
  cancelExport: (job: string) => invoke('cancel_export', { job }),
  reveal: (id: string) => invoke('reveal_item', { id }),
  copy: (ids: string[]) => invoke('copy_items', { ids }),
  openFolder: () => invoke('open_folder'),
  openLink: (link: Link) => invoke('open_link', { link }),
  devices: () => invoke<Devices>('list_devices'),
  displays: () => invoke<Display[]>('list_displays'),
  fonts: () => invoke<Font[]>('list_fonts'),
  games: () => invoke<InstalledGame[]>('list_games'),
  openApps: () => invoke<Named[]>('list_open_apps'),
  shortcuts: () => invoke<Shortcuts>('get_shortcuts'),
  setShortcut: (place: ShortcutPlace, on: boolean) => invoke('set_shortcut', { place, on }),
  checkUpdate: () => invoke<NewVersion | null>('check_update'),
  postponeUpdate: () => invoke('postpone_update'),
  installUpdate: () => invoke('install_update'),
  startLevels: (audio: Audio) => invoke('start_levels', { audio }),
  stopLevels: () => invoke('stop_levels'),
  recordSample: (source: Source) => invoke<ArrayBuffer>('record_sample', { source }),
  learnHotkey: () => invoke<string | null>('learn_hotkey'),
  importSound: (sound: Sound, path: string) => invoke('import_sound', { sound, path }),
  playSound: (sound: Sound, general: Settings['general']) => invoke('play_sound', { sound, general }),
  toggleRecording: () => invoke('toggle_recording'),
  saveClip: () => invoke('save_clip'),
  toggleStream: () => invoke('toggle_stream'),
  streamKeys: () => invoke<string[]>('list_stream_keys'),
  setStreamKey: (id: string, key: string) => invoke('set_stream_key', { id, key }),
  openStreamPage: (platform: Platform) => invoke('open_stream_page', { platform }),
  uploads: () => invoke<Upload[]>('get_uploads'),
  accounts: () => invoke<Account[]>('list_accounts'),
  connect: (service: Service, details: Record<string, string>) => invoke('connect_account', { service, details }),
  cancelConnect: () => invoke('cancel_connect'),
  disconnect: (service: Service) => invoke('disconnect_account', { service }),
  upload: (ids: string[], service: Service, deleteAfter: boolean) => invoke('upload_items', { ids, service, delete: deleteAfter }),
  retryUpload: (job: string) => invoke('retry_upload', { job }),
  cancelUpload: (job: string) => invoke('cancel_upload', { job }),
  openUpload: (id: string, service: Service) => invoke('open_upload', { id, service }),
  openWindow: () => invoke('open_main'),
  quit: () => invoke('quit_app'),
}

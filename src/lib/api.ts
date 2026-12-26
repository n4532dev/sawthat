import { convertFileSrc, invoke } from '@tauri-apps/api/core'

export type AutoStart = 'off' | 'gameLaunch' | 'gameDetected' | 'sawthatLaunch'
export type Keep = 'full' | 'firstHalf' | 'secondHalf'
export type Sound = 'saved' | 'on' | 'off'
export type ShortcutPlace = 'programs' | 'desktop'
export type Link = 'github' | 'website' | 'discord'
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
    startKey: string
    saveKey: string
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
  thumb: string
  strip: string
}

export interface Crop {
  x: number
  y: number
  w: number
  h: number
}

export interface Edit {
  segments: [number, number][]
  crop: Crop | null
  volumes: number[]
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

export interface ExportRequest extends Edit {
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
  exportVideo: (request: ExportRequest) => invoke<string>('export_video', { export: request }),
  cancelExport: (job: string) => invoke('cancel_export', { job }),
  reveal: (id: string) => invoke('reveal_item', { id }),
  copy: (ids: string[]) => invoke('copy_items', { ids }),
  openFolder: () => invoke('open_folder'),
  openLink: (link: Link) => invoke('open_link', { link }),
  devices: () => invoke<Devices>('list_devices'),
  displays: () => invoke<Display[]>('list_displays'),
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
  openWindow: () => invoke('open_main'),
  quit: () => invoke('quit_app'),
}

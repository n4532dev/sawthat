import type { Crop, Edit, Font, Item, Overlay, Transition } from '../api'

const shortest = 0.1

export interface Selection {
  kind: 'segment' | 'transition' | 'overlay'
  index: number
}

export interface Blend {
  index: number
  kind: Transition['kind']
  progress: number
  incoming: boolean
  other: number | null
}

// edits saved before fonts had their own weight only hold the family name
function savedFont(font: Font | string): Font {
  if (typeof font !== 'string') return font
  return { name: font.replace(' Variable', ''), family: font, weight: 700, stretch: 5, italic: false }
}

export class Edits {
  segments = $state<[number, number][]>([])
  crop = $state<Crop | null>(null)
  volumes = $state<number[]>([])
  transitions = $state<(Transition | null)[]>([])
  overlays = $state<Overlay[]>([])
  selected = $state<Selection | null>(null)
  private past = $state<string[]>([])
  private future = $state<string[]>([])
  private duration: number

  constructor(item: Item) {
    this.duration = item.duration
    const count = item.tracks.length > 1 ? item.tracks.length - 1 : item.tracks.length
    const saved = $state.snapshot(item.edit) as Edit | undefined
    this.segments = saved?.segments?.length ? saved.segments : [[0, item.duration]]
    this.crop = saved?.crop ?? null
    this.volumes = Array.from({ length: count }, (_, i) => saved?.volumes?.[i] ?? 1)
    this.transitions = Array.from({ length: this.segments.length + 1 }, (_, i) => saved?.transitions?.[i] ?? null)
    this.overlays = (saved?.overlays ?? []).map((o) => ({ ...o, font: savedFont(o.font) }))
  }

  get canUndo() {
    return this.past.length > 0
  }

  get canRedo() {
    return this.future.length > 0
  }

  get length() {
    return this.toOutput(this.segments.at(-1)![1])
  }

  get transition() {
    return this.selected?.kind === 'transition' ? this.transitions[this.selected.index] : null
  }

  get overlay() {
    return this.selected?.kind === 'overlay' ? this.overlays[this.selected.index] : null
  }

  get changed() {
    const [first] = this.segments
    return this.segments.length !== 1 || first[0] > 0 || first[1] < this.duration || !!this.crop || this.volumes.some((v) => v !== 1) || this.transitions.some(Boolean) || this.overlays.length > 0
  }

  snapshot(): Edit {
    return $state.snapshot({ segments: this.segments, crop: this.crop, volumes: this.volumes, transitions: this.transitions, overlays: this.overlays })
  }

  mark() {
    const now = JSON.stringify(this.snapshot())
    if (this.past.at(-1) !== now) this.past.push(now)
    if (this.past.length > 100) this.past.shift()
    this.future = []
  }

  private restore(from: string[], to: string[]) {
    const now = JSON.stringify(this.snapshot())
    let state = from.pop()
    while (state === now) state = from.pop()
    if (!state) return
    to.push(now)
    const edit: Edit = JSON.parse(state)
    this.segments = edit.segments
    this.crop = edit.crop
    this.volumes = edit.volumes
    this.transitions = edit.transitions
    this.overlays = edit.overlays
    this.selected = null
  }

  undo() {
    this.restore(this.past, this.future)
  }

  redo() {
    this.restore(this.future, this.past)
  }

  at(time: number) {
    return this.segments.findIndex(([a, b]) => time >= a && time < b)
  }

  canSplit(time: number) {
    const s = this.segments[this.at(time)]
    return !!s && time - s[0] > shortest && s[1] - time > shortest
  }

  split(time: number) {
    if (!this.canSplit(time)) return
    this.mark()
    const i = this.at(time)
    const [a, b] = this.segments[i]
    this.segments.splice(i, 1, [a, time], [time, b])
    this.transitions.splice(i + 1, 0, null)
    this.select('segment', i + 1)
  }

  remove(i: number) {
    if (this.segments.length < 2 || !this.segments[i]) return
    this.mark()
    const last = i === this.segments.length - 1
    const kept = i === 0 || last ? this.transitions[last ? i + 1 : i] : (this.transitions[i] ?? this.transitions[i + 1])
    this.segments.splice(i, 1)
    this.transitions.splice(i, 2, kept)
    this.selected = null
  }

  trim(i: number, side: 0 | 1, time: number) {
    const s = this.segments[i]
    if (side === 0) s[0] = Math.max(this.segments[i - 1]?.[1] ?? 0, Math.min(time, s[1] - shortest))
    else s[1] = Math.min(this.segments[i + 1]?.[0] ?? this.duration, Math.max(time, s[0] + shortest))
  }

  trimHere(side: 0 | 1, time: number) {
    let i = this.at(time)
    if (i < 0) i = side === 0 ? this.segments.findIndex(([a]) => a > time) : this.segments.findLastIndex(([, b]) => b <= time)
    if (i < 0) return
    this.mark()
    this.trim(i, side, time)
  }

  select(kind: Selection['kind'], index: number) {
    this.selected = { kind, index }
  }

  isSelected(kind: Selection['kind'], index: number) {
    return this.selected?.kind === kind && this.selected.index === index
  }

  isEdge(i: number) {
    return i === 0 || i === this.segments.length
  }

  overlap(i: number) {
    const half = (s?: [number, number]) => (s ? (s[1] - s[0]) / 2 : Infinity)
    return Math.min(this.transitions[i]?.duration ?? 0, half(this.segments[i - 1]), half(this.segments[i]))
  }

  blend(time: number): Blend | null {
    const i = this.at(time)
    if (i < 0) return null
    const [a, b] = this.segments[i]
    const into = this.overlap(i)
    const out = this.overlap(i + 1)
    if (time < a + into) {
      const before = this.segments[i - 1]
      return { index: i, kind: this.transitions[i]!.kind, progress: (time - a) / into, incoming: true, other: before ? before[1] - into + time - a : null }
    }
    if (time < b - out || !out) return null
    const since = time - b + out
    const after = this.segments[i + 1]
    return { index: i + 1, kind: this.transitions[i + 1]!.kind, progress: since / out, incoming: false, other: after ? after[0] + since : null }
  }

  private offsets() {
    let at = 0
    return this.segments.map(([a, b], i) => {
      const start = i ? at - this.overlap(i) : 0
      at = start + b - a
      return start
    })
  }

  toOutput(time: number): number {
    const starts = this.offsets()
    const i = this.segments.findIndex(([, b]) => time <= b)
    if (i < 0) return this.length
    return starts[i] + Math.max(0, time - this.segments[i][0])
  }

  toSource(output: number) {
    const starts = this.offsets()
    const i = Math.max(0, starts.findLastIndex((s) => s <= output))
    const [a, b] = this.segments[i]
    return Math.min(b, a + output - starts[i])
  }

  setTransition(i: number, transition: Transition | null) {
    this.mark()
    this.transitions[i] = transition
    if (transition) this.select('transition', i)
    else this.selected = null
  }

  addOverlay(overlay: Overlay) {
    this.mark()
    this.overlays.push(overlay)
    this.select('overlay', this.overlays.length - 1)
  }

  removeOverlay(i: number) {
    this.mark()
    this.overlays.splice(i, 1)
    this.selected = null
  }

  raiseOverlay(i: number) {
    this.mark()
    this.overlays.push(...this.overlays.splice(i, 1))
    this.select('overlay', this.overlays.length - 1)
  }

  moveOverlay(i: number, start: number) {
    const o = this.overlays[i]
    const length = o.end - o.start
    o.start = Math.max(0, Math.min(start, this.duration - length))
    o.end = o.start + length
  }

  trimOverlay(i: number, side: 0 | 1, time: number) {
    const o = this.overlays[i]
    if (side === 0) o.start = Math.max(0, Math.min(time, o.end - shortest))
    else o.end = Math.min(this.duration, Math.max(time, o.start + shortest))
  }

  next(time: number) {
    for (const [a, b] of this.segments) {
      if (time < a) return a
      if (time < b - 0.004) return time
    }
    return null
  }
}

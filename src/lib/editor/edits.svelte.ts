import type { Crop, Edit, Item } from '../api'

const shortest = 0.1

export class Edits {
  segments = $state<[number, number][]>([])
  crop = $state<Crop | null>(null)
  volumes = $state<number[]>([])
  selected = $state<number | null>(null)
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
  }

  get canUndo() {
    return this.past.length > 0
  }

  get canRedo() {
    return this.future.length > 0
  }

  get length() {
    return this.segments.reduce((sum, [a, b]) => sum + b - a, 0)
  }

  get changed() {
    const [first] = this.segments
    return this.segments.length !== 1 || first[0] > 0 || first[1] < this.duration || !!this.crop || this.volumes.some((v) => v !== 1)
  }

  snapshot(): Edit {
    return $state.snapshot({ segments: this.segments, crop: this.crop, volumes: this.volumes })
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
    this.selected = i + 1
  }

  remove(i: number) {
    if (this.segments.length < 2 || !this.segments[i]) return
    this.mark()
    this.segments.splice(i, 1)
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

  next(time: number) {
    for (const [a, b] of this.segments) {
      if (time < a) return a
      if (time < b - 0.004) return time
    }
    return null
  }
}

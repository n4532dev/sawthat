import { fileUrl, type EditorTrack, type Item } from '../api'
import type { Edits } from './edits.svelte'

class Deck {
  private audio: HTMLAudioElement[] = []
  private gains: GainNode[] = []
  private out: GainNode
  private wanted: number | null = null
  private aimed = NaN
  private level = 1
  private opened = false

  constructor(
    readonly video: HTMLVideoElement,
    private url: string,
    private context: AudioContext,
    master: GainNode,
  ) {
    this.out = context.createGain()
    this.out.connect(master)
    video.crossOrigin = 'anonymous'
    video.onseeked = () => {
      if (this.wanted === null) return
      const next = this.wanted
      this.wanted = null
      video.currentTime = next
    }
  }

  get time() {
    return this.wanted ?? this.video.currentTime
  }

  open(tracks: EditorTrack[], volumes: number[]) {
    if (!this.opened) this.video.src = this.url
    this.opened = true
    if (this.gains.length) return
    for (const track of tracks) {
      let source: HTMLMediaElement = this.video
      if (track.audio) {
        const element = new Audio()
        element.crossOrigin = 'anonymous'
        element.preservesPitch = false
        element.src = fileUrl(track.audio)
        this.audio.push(element)
        source = element
      }
      const gain = this.context.createGain()
      this.context.createMediaElementSource(source).connect(gain).connect(this.out)
      this.gains.push(gain)
    }
    this.video.muted = this.audio.length > 0
    this.setVolumes(volumes)
  }

  setVolumes(volumes: number[]) {
    this.gains.forEach((g, i) => (g.gain.value = volumes[i] ?? 1))
  }

  setLevel(level: number) {
    if (level === this.level) return
    this.level = level
    this.out.gain.setTargetAtTime(level, this.context.currentTime, 0.008)
  }

  aim(time: number, withAudio: boolean) {
    if (time === this.aimed && this.video.paused) return
    this.aimed = time
    if (this.video.seeking) this.wanted = time
    else this.video.currentTime = time
    if (withAudio) this.audio.forEach((a) => (a.currentTime = time))
  }

  play() {
    this.aimed = NaN
    for (const a of this.audio) {
      if (Math.abs(a.currentTime - this.time) > 0.005) a.currentTime = this.time
      a.play().catch(() => {})
    }
    return this.video.play()
  }

  pause() {
    if (this.video.paused) return
    this.video.pause()
    this.audio.forEach((a) => a.pause())
  }

  sync() {
    const now = this.video.currentTime
    for (const a of this.audio) {
      if (a.seeking) continue
      const off = a.currentTime - now
      if (Math.abs(off) > 0.12) a.currentTime = now
      a.playbackRate = Math.abs(off) > 0.012 ? 1 - Math.max(-0.02, Math.min(0.02, off * 0.4)) : 1
    }
  }

  close() {
    for (const media of [this.video, ...this.audio]) {
      media.pause()
      media.removeAttribute('src')
      media.load()
    }
  }
}

export class Player {
  time = $state(0)
  playing = $state(false)
  failed = $state(false)
  front = $state(0)

  private decks: Deck[]
  private tracks: EditorTrack[] = []
  private master: GainNode
  private context = new AudioContext()
  private frame = 0
  private closed = false

  constructor(
    videos: HTMLVideoElement[],
    item: Item,
    private edits: Edits,
  ) {
    this.master = this.context.createGain()
    this.master.connect(this.context.destination)
    this.decks = videos.map((video) => new Deck(video, fileUrl(item.path), this.context, this.master))
    for (const deck of this.decks) {
      deck.video.onended = () => deck === this.main && this.pause()
    }
    videos[0].onerror = () => (this.failed = true)
    this.main.open([], [])
    this.loop = this.loop.bind(this)
    this.frame = requestAnimationFrame(this.loop)
  }

  private get main() {
    return this.decks[this.front]
  }

  private get spare() {
    return this.decks[1 - this.front]
  }

  connect(tracks: EditorTrack[]) {
    if (this.closed) return
    this.tracks = tracks
    this.main.open(tracks, this.edits.volumes)
    if (this.playing) this.play()
  }

  setVolumes(volumes: number[]) {
    this.decks.forEach((d) => d.setVolumes(volumes))
  }

  setMaster(volume: number) {
    this.master.gain.value = volume
  }

  play() {
    this.playing = true
    this.context.resume()
    const blend = this.edits.blend(this.time)
    if (blend && !blend.incoming && blend.other !== null) return this.handOver(blend.other)
    this.main.play().catch(() => (this.playing = false))
  }

  pause() {
    this.playing = false
    this.decks.forEach((d) => d.pause())
    this.time = this.main.time
  }

  seek(time: number) {
    this.time = time
    this.main.aim(time, this.playing)
    const other = this.edits.blend(time)?.other
    if (other != null) this.ready(other)
  }

  close() {
    this.closed = true
    cancelAnimationFrame(this.frame)
    this.decks.forEach((d) => d.close())
    this.context.close()
  }

  private ready(time: number) {
    this.spare.open(this.tracks, this.edits.volumes)
    this.spare.aim(time, true)
  }

  private handOver(time: number) {
    this.ready(time)
    this.front = 1 - this.front
    this.time = time
    this.main.play().catch(() => (this.playing = false))
    if (!this.edits.blend(time)) this.spare.pause()
  }

  private loop() {
    this.frame = requestAnimationFrame(this.loop)
    if (!this.playing) {
      const other = this.edits.blend(this.time)?.other
      if (other != null) this.ready(other)
      return
    }
    if (this.main.video.seeking) return this.spare.pause()

    const now = this.main.video.currentTime
    const { segments } = this.edits
    const i = this.edits.at(now)
    const next = segments.find(([a]) => a > now)
    const leave = i < 0 ? now : segments[i][1] - (next ? this.edits.overlap(i + 1) : 0)
    if (now >= leave - 0.004) {
      if (!next) return this.pause()
      if (this.edits.overlap(segments.indexOf(next)) || next[0] - now > 0.02) return this.handOver(next[0])
    }

    this.time = now
    this.main.sync()
    const blend = this.edits.blend(now)
    this.main.setLevel(blend ? (blend.incoming ? blend.progress : 1 - blend.progress) : 1)
    if (blend?.incoming && blend.other !== null) this.playTail(blend.other, segments[blend.index - 1][1], 1 - blend.progress)
    else {
      this.spare.pause()
      if (next) this.ready(next[0])
    }
  }

  private playTail(time: number, end: number, level: number) {
    this.spare.setLevel(level)
    if (this.spare.video.seeking) return
    if (this.spare.video.currentTime > Math.min(time + 0.1, end - 0.01)) return this.spare.pause()
    if (this.spare.video.paused) this.spare.play().catch(() => {})
    this.spare.sync()
  }
}

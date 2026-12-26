import { fileUrl, type EditorTrack, type Item } from '../api'

export class Player {
  time = $state(0)
  playing = $state(false)
  ready = $state(false)
  failed = $state(false)

  private video: HTMLVideoElement
  private audio: HTMLAudioElement[] = []
  private gains: GainNode[] = []
  private master: GainNode
  private context = new AudioContext()
  private frame = 0
  private wanted: number | null = null
  private closed = false

  onframe: (time: number) => number | null = (t) => t

  constructor(video: HTMLVideoElement, item: Item) {
    this.video = video
    this.master = this.context.createGain()
    this.master.connect(this.context.destination)
    video.crossOrigin = 'anonymous'
    video.src = fileUrl(item.path)
    video.onloadeddata = () => (this.ready = true)
    video.onerror = () => (this.failed = true)
    video.onseeked = () => {
      if (this.wanted === null) return
      const next = this.wanted
      this.wanted = null
      video.currentTime = next
    }
    video.onended = () => this.pause()
    this.loop = this.loop.bind(this)
    this.frame = requestAnimationFrame(this.loop)
  }

  connect(tracks: EditorTrack[], volumes: number[]) {
    if (this.closed) return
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
      this.context.createMediaElementSource(source).connect(gain).connect(this.master)
      this.gains.push(gain)
    }
    this.video.muted = this.audio.length > 0
    this.setVolumes(volumes)
    if (this.playing) this.play()
  }

  setVolumes(volumes: number[]) {
    this.gains.forEach((g, i) => (g.gain.value = volumes[i] ?? 1))
  }

  setMaster(volume: number) {
    this.master.gain.value = volume
  }

  play() {
    this.playing = true
    this.context.resume()
    this.video.play().catch(() => (this.playing = false))
    for (const a of this.audio) {
      a.currentTime = this.video.currentTime
      a.play().catch(() => {})
    }
  }

  pause() {
    this.playing = false
    this.video.pause()
    this.audio.forEach((a) => a.pause())
    this.time = this.wanted ?? this.video.currentTime
  }

  seek(time: number) {
    this.time = time
    if (this.video.seeking) this.wanted = time
    else this.video.currentTime = time
    if (this.playing) this.audio.forEach((a) => (a.currentTime = time))
  }

  close() {
    this.closed = true
    cancelAnimationFrame(this.frame)
    for (const media of [this.video, ...this.audio]) {
      media.pause()
      media.removeAttribute('src')
      media.load()
    }
    this.context.close()
  }

  private loop() {
    this.frame = requestAnimationFrame(this.loop)
    if (!this.playing || this.video.seeking) return
    const now = this.video.currentTime
    const next = this.onframe(now)
    if (next === null) return this.pause()
    if (next !== now) return this.seek(next)
    this.time = now
    for (const a of this.audio) {
      if (a.seeking) continue
      const off = a.currentTime - now
      if (Math.abs(off) > 0.12) a.currentTime = now
      a.playbackRate = Math.abs(off) > 0.012 ? 1 - Math.max(-0.02, Math.min(0.02, off * 0.4)) : 1
    }
  }
}

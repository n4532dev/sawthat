import { fileUrl, type Crop, type Font, type Overlay, type OverlayKind, type RenderedOverlay, type TextStyle } from '../api'
import type { Option } from '../ui/Select.svelte'
import type { IconName } from '../ui/Icon.svelte'

export const kinds: { kind: OverlayKind; icon: IconName }[] = [
  { kind: 'text', icon: 'text' },
  { kind: 'image', icon: 'image' },
  { kind: 'box', icon: 'box' },
  { kind: 'circle', icon: 'circle' },
  { kind: 'arrow', icon: 'arrow' },
  { kind: 'blur', icon: 'blur' },
]

const stretches = ['normal', 'ultra-condensed', 'extra-condensed', 'condensed', 'semi-condensed', 'normal', 'semi-expanded', 'expanded', 'extra-expanded', 'ultra-expanded']

export const ownFonts: Font[] = ['Geist', 'Geist Mono'].map((name) => ({ name, family: `${name} Variable`, weight: 700, stretch: 5, italic: false }))

const cssFont = ({ family, weight, stretch, italic }: Font, size: number) => `${italic ? 'italic ' : ''}${weight} ${stretches[stretch]} ${size}px '${family.replace(/['\\]/g, '\\$&')}'`

export function fontOptions(installed: Font[]): Option<string>[] {
  const option = (group: string) => (font: Font) => ({ value: font.name, label: font.name, hint: 'Abc 123', group, font: cssFont(font, 15) })
  return [...ownFonts.map(option('included')), ...installed.map(option('on this pc'))]
}

export const textStyles: Option<TextStyle>[] = [
  { value: 'shadow', label: 'shadow' },
  { value: 'outline', label: 'outline' },
  { value: 'label', label: 'label' },
  { value: 'plain', label: 'plain' },
]

// text is laid out at this size and scaled, so it wraps and measures the same in the preview and the export
const em = 100
const lineHeight = 1.2 * em
const padX = 0.4 * em
const padY = 0.24 * em

const fontOf = (o: Overlay) => `${cssFont(o.font, em)}, 'Segoe UI Emoji', sans-serif`
const linesOf = (o: Overlay) => (o.text || ' ').split('\n')
const measuring = document.createElement('canvas').getContext('2d')!

function textSize(o: Overlay) {
  measuring.font = fontOf(o)
  const lines = linesOf(o)
  return { width: Math.max(...lines.map((l) => measuring.measureText(l).width)) + padX * 2, height: lines.length * lineHeight + padY * 2 }
}

const fontScale = (o: Overlay) => o.h / textSize(o).height

export function fitText(o: Overlay, aspect: number, scale: number) {
  const { width, height } = textSize(o)
  o.h = height * scale
  o.w = (width * scale) / aspect
}

export async function restyle(o: Overlay, change: Partial<Overlay>, aspect: number) {
  const scale = fontScale(o)
  Object.assign(o, change)
  await document.fonts.load(fontOf(o))
  fitText(o, aspect, scale)
}

const images = new Map<string, Promise<HTMLImageElement>>()

export function loadImage(path: string) {
  let image = images.get(path)
  if (!image) {
    image = new Promise((resolve, reject) => {
      const element = new Image()
      element.crossOrigin = 'anonymous'
      element.onload = () => resolve(element)
      element.onerror = () => reject(new Error('that picture could not be opened'))
      element.src = fileUrl(path)
    })
    image.catch(() => images.delete(path))
    images.set(path, image)
  }
  return image
}

export async function create(kind: OverlayKind, start: number, end: number, view: Crop, aspect: number, path = ''): Promise<Overlay> {
  const size = 0.3 * Math.min(view.h, view.w * aspect)
  const overlay: Overlay = {
    kind,
    start,
    end,
    x: view.x + view.w / 2,
    y: view.y + view.h / 2,
    w: (size * 1.5) / aspect,
    h: size,
    angle: 0,
    opacity: 1,
    fade: kind === 'text' || kind === 'image' ? 0.2 : 0,
    color: kind === 'text' || kind === 'image' ? '#ffffff' : '#ff4d4d',
    text: kind === 'text' ? 'text' : '',
    font: ownFonts[0],
    style: 'shadow',
    filled: false,
    thickness: 0.008,
    strength: 0.5,
    path,
  }
  if (kind === 'text') {
    await document.fonts.load(fontOf(overlay))
    fitText(overlay, aspect, (size * 0.36) / em)
  } else if (kind === 'image') {
    const { naturalWidth, naturalHeight } = await loadImage(path)
    const shape = naturalWidth / naturalHeight
    const height = Math.min(size * 1.6, (view.w * aspect * 0.8) / shape)
    overlay.h = height
    overlay.w = (height * shape) / aspect
  } else if (kind === 'circle') {
    overlay.w = size / aspect
  } else if (kind === 'arrow') {
    overlay.h = size * 0.35
  }
  return overlay
}

export async function prepare(o: Overlay) {
  if (o.kind === 'image') return loadImage(o.path)
  if (o.kind === 'text') await document.fonts.load(fontOf(o))
  return null
}

function contrast(color: string) {
  const [r, g, b] = [1, 3, 5].map((i) => parseInt(color.slice(i, i + 2), 16))
  return r * 0.299 + g * 0.587 + b * 0.114 > 140 ? '#111111' : '#ffffff'
}

function drawText(g: CanvasRenderingContext2D, o: Overlay, width: number, height: number) {
  const scale = height / textSize(o).height
  g.scale(scale, scale)
  const [w, h] = [width / scale, height / scale]
  if (o.style === 'label') {
    g.beginPath()
    g.roundRect(-w / 2, -h / 2, w, h, 0.22 * em)
    g.fill()
    g.fillStyle = contrast(o.color)
  }
  g.font = fontOf(o)
  g.textAlign = 'center'
  g.textBaseline = 'middle'
  linesOf(o).forEach((line, i) => {
    const y = -h / 2 + padY + (i + 0.54) * lineHeight
    if (o.style === 'outline') {
      g.strokeStyle = contrast(o.color)
      g.lineWidth = 0.16 * em
      g.lineJoin = 'round'
      g.strokeText(line, 0, y)
    } else if (o.style === 'shadow') {
      g.shadowColor = 'rgb(0 0 0 / 0.7)'
      g.shadowBlur = 0.16 * em * scale
      g.shadowOffsetY = 0.04 * em * scale
    }
    g.fillText(line, 0, y)
  })
}

function drawArrow(g: CanvasRenderingContext2D, w: number, h: number) {
  const head = Math.min(w * 0.6, h * 0.9)
  const shaft = h * 0.17
  const neck = w / 2 - head
  g.beginPath()
  g.moveTo(-w / 2, -shaft)
  g.lineTo(neck, -shaft)
  g.lineTo(neck, -h / 2)
  g.lineTo(w / 2, 0)
  g.lineTo(neck, h / 2)
  g.lineTo(neck, shaft)
  g.lineTo(-w / 2, shaft)
  g.closePath()
  g.fill()
}

export function draw(g: CanvasRenderingContext2D, o: Overlay, frameWidth: number, frameHeight: number, image: HTMLImageElement | null) {
  const [w, h] = [o.w * frameWidth, o.h * frameHeight]
  g.fillStyle = g.strokeStyle = o.color
  if (o.kind === 'text') return drawText(g, o, w, h)
  if (o.kind === 'arrow') return drawArrow(g, w, h)
  if (o.kind === 'image') {
    g.imageSmoothingQuality = 'high'
    if (image) g.drawImage(image, -w / 2, -h / 2, w, h)
    return
  }
  const line = o.filled ? 0 : Math.min(o.thickness * frameHeight, w / 2, h / 2)
  g.lineWidth = line
  g.beginPath()
  if (o.kind === 'circle') g.ellipse(0, 0, (w - line) / 2, (h - line) / 2, 0, 0, Math.PI * 2)
  else g.rect((line - w) / 2, (line - h) / 2, w - line, h - line)
  if (o.filled) g.fill()
  else g.stroke()
}

export const blurSize = (o: Overlay, frameHeight: number) => o.strength * 0.05 * frameHeight

export const isShown = (o: Overlay, time: number) => time >= o.start && time < o.end

export function visibility(o: Overlay, time: number) {
  const fade = Math.min(o.fade, (o.end - o.start) / 2)
  return fade ? Math.min(1, (time - o.start) / fade, (o.end - time) / fade) : 1
}

export async function render(o: Overlay, frameWidth: number, frameHeight: number): Promise<RenderedOverlay | null> {
  const [w, h] = [o.w * frameWidth, o.h * frameHeight]
  const [cos, sin] = [Math.abs(Math.cos(o.angle)), Math.abs(Math.sin(o.angle))]
  const [halfW, halfH] = [(w * cos + h * sin) / 2, (w * sin + h * cos) / 2]
  const [cx, cy] = [o.x * frameWidth, o.y * frameHeight]
  const even = (v: number, max: number) => Math.max(0, Math.min(max, Math.round(v / 2) * 2))
  const spare = o.kind === 'blur' ? 0 : 2
  const [left, top] = [even(cx - halfW - spare, frameWidth), even(cy - halfH - spare, frameHeight)]
  const width = even(cx + halfW + spare, frameWidth) - left
  const height = even(cy + halfH + spare, frameHeight) - top
  if (width < 2 || height < 2) return null

  const place = { start: o.start, end: o.end, x: left, y: top, w: width, h: height }
  if (o.kind === 'blur') return { ...place, fade: 0, blur: blurSize(o, frameHeight), image: null }

  const image = await prepare(o)
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const g = canvas.getContext('2d')!
  g.translate(cx - left, cy - top)
  g.rotate(o.angle)
  draw(g, o, frameWidth, frameHeight, image)
  g.resetTransform()
  g.shadowColor = 'transparent'
  g.globalCompositeOperation = 'destination-in'
  g.fillStyle = `rgb(0 0 0 / ${o.opacity})`
  g.fillRect(0, 0, width, height)
  return { ...place, fade: o.fade, blur: 0, image: canvas.toDataURL('image/png').split(',')[1] }
}

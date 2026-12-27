import type { TransitionKind } from '../api'
import type { Option } from '../ui/Select.svelte'

const directions = ['left', 'right', 'up', 'down'] as const
const everyWay = (kind: 'slide' | 'cover' | 'reveal' | 'wipe' | 'smooth', name: string, group: string) => directions.map((d) => ({ value: `${kind}${d}` as TransitionKind, label: `${name} ${d}`, group }))

export const transitions: Option<TransitionKind>[] = [
  { value: 'fade', label: 'crossfade', group: 'fade' },
  { value: 'fadeblack', label: 'fade through black', group: 'fade' },
  { value: 'fadewhite', label: 'fade through white', group: 'fade' },
  { value: 'zoomin', label: 'zoom', group: 'fade' },
  ...everyWay('slide', 'slide', 'move'),
  ...everyWay('cover', 'cover', 'move'),
  ...everyWay('reveal', 'reveal', 'move'),
  ...everyWay('wipe', 'wipe', 'wipe'),
  ...everyWay('smooth', 'soft wipe', 'wipe'),
  { value: 'circleopen', label: 'circle open', group: 'shape' },
  { value: 'circleclose', label: 'circle close', group: 'shape' },
  { value: 'vertopen', label: 'doors open', group: 'shape' },
  { value: 'vertclose', label: 'doors close', group: 'shape' },
  { value: 'horzopen', label: 'blinds open', group: 'shape' },
  { value: 'horzclose', label: 'blinds close', group: 'shape' },
  { value: 'radial', label: 'clock', group: 'shape' },
]

export const edgeTransitions = (opening: boolean): Option<TransitionKind>[] => [
  { value: 'fadeblack', label: opening ? 'fade from black' : 'fade to black' },
  { value: 'fadewhite', label: opening ? 'fade from white' : 'fade to white' },
]

function smooth(from: number, to: number, value: number) {
  const t = Math.max(0, Math.min(1, (value - from) / (to - from)))
  return t * t * (3 - 2 * t)
}

// the curves below are the ones ffmpeg uses in xfade, so the preview matches the exported file
function dip(progress: number, incoming: boolean) {
  const left = 1 - progress
  const next = progress * (1 - smooth(0.2, 1, left))
  return `opacity:${incoming ? next : (left * smooth(0.8, 1, left)) / (1 - next || 1)}`
}

type Look = (progress: number, incoming: boolean) => string

const move =
  (axis: 'X' | 'Y', direction: number, moves: 'both' | 'incoming' | 'outgoing' = 'both'): Look =>
  (progress, incoming) => {
    const top = moves === 'outgoing' && !incoming ? 'z-index:3;' : ''
    if (moves !== 'both' && (moves === 'incoming') !== incoming) return top
    return `${top}transform:translate${axis}(${(incoming ? 1 - progress : -progress) * direction * 100}%)`
  }

const wipe =
  (inset: (hidden: string) => string): Look =>
  (progress, incoming) =>
    incoming ? `clip-path:inset(${inset(`${(1 - progress) * 100}%`)})` : ''

const steps = 48

const mask =
  (gradient: string, weight: (at: number, left: number) => number): Look =>
  (progress, incoming) => {
    if (!incoming) return ''
    const stops = Array.from({ length: steps + 1 }, (_, i) => `rgb(0 0 0 / ${smooth(0, 1, weight(i / steps, 1 - progress)).toFixed(4)}) ${(i / steps) * 100}%`)
    return `mask-image:${gradient}, ${stops.join()})`
  }

const softWipe = (toward: string) => mask(`linear-gradient(to ${toward}`, (at, left) => 1 + at - left * 2)
const open = (toward: string) => mask(`linear-gradient(to ${toward}`, (at, left) => 2 - Math.abs(at * 2 - 1) - left * 2)
const close = (toward: string) => mask(`linear-gradient(to ${toward}`, (at, left) => 1 + Math.abs(at * 2 - 1) - left * 2)
const circle = 'radial-gradient(circle farthest-corner'

const looks: Record<TransitionKind, Look> = {
  fade: (p, incoming) => (incoming ? `opacity:${p}` : ''),
  fadeblack: dip,
  fadewhite: dip,
  zoomin: (p, incoming) => (incoming ? `opacity:${1 - smooth(0, 0.5, 1 - p)}` : `transform:scale(${1 / Math.max(0.01, smooth(0.5, 1, 1 - p))})`),
  slideleft: move('X', 1),
  slideright: move('X', -1),
  slideup: move('Y', 1),
  slidedown: move('Y', -1),
  coverleft: move('X', 1, 'incoming'),
  coverright: move('X', -1, 'incoming'),
  coverup: move('Y', 1, 'incoming'),
  coverdown: move('Y', -1, 'incoming'),
  revealleft: move('X', 1, 'outgoing'),
  revealright: move('X', -1, 'outgoing'),
  revealup: move('Y', 1, 'outgoing'),
  revealdown: move('Y', -1, 'outgoing'),
  wipeleft: wipe((hidden) => `0 0 0 ${hidden}`),
  wiperight: wipe((hidden) => `0 ${hidden} 0 0`),
  wipeup: wipe((hidden) => `${hidden} 0 0 0`),
  wipedown: wipe((hidden) => `0 0 ${hidden} 0`),
  smoothleft: softWipe('right'),
  smoothright: softWipe('left'),
  smoothup: softWipe('bottom'),
  smoothdown: softWipe('top'),
  circleopen: mask(circle, (at, left) => 1 - at - (left - 0.5) * 3),
  circleclose: mask(circle, (at, left) => at + (0.5 - left) * 3),
  vertopen: open('right'),
  vertclose: close('right'),
  horzopen: open('bottom'),
  horzclose: close('bottom'),
  radial: mask('conic-gradient(from 0deg', (at, left) => Math.PI * (1 - at * 2) - (left - 0.5) * Math.PI * 2.5),
}

export function layerStyle(kind: TransitionKind, progress: number, incoming: boolean, edge: boolean) {
  if (edge) return `opacity:${incoming ? progress : 1 - progress}`
  return `z-index:${incoming ? 2 : 1};${looks[kind](progress, incoming)}`
}

import type { Filters, Source } from '../api'

export const noFilters = (): Filters => ({
  channels: 'stereo',
  lowCut: false,
  echo: false,
  echoDevice: '',
  noise: 'off',
  gate: false,
  gateLevel: -45,
  gain: 0,
  autoGain: false,
  compressor: 'off',
  offset: 0,
})

export const isMicrophone = (s: Source) => s.kind === 'input' || s.kind === 'defaultInput'

export function activeFilters(source: Source) {
  const f = source.filters
  const on = [f.channels !== 'stereo', f.lowCut, f.echo && isMicrophone(source), f.noise !== 'off', f.gate, f.gain !== 0, f.autoGain, f.compressor !== 'off', f.offset !== 0]
  return on.filter(Boolean).length
}

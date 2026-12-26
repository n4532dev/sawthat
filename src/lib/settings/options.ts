import type { AutoStart, Keep } from '../api'

export const keeps: { value: Keep; label: string }[] = [
  { value: 'full', label: 'full session' },
  { value: 'firstHalf', label: 'first half' },
  { value: 'secondHalf', label: 'second half' },
]

export const starts: { value: AutoStart; label: string; about: string }[] = [
  { value: 'off', label: 'only by hotkey', about: 'nothing starts on its own' },
  { value: 'gameLaunch', label: 'game launch', about: 'when a game is opened while sawthat is running' },
  { value: 'gameDetected', label: 'game detected', about: 'any open game, even one that was open before sawthat' },
  { value: 'sawthatLaunch', label: 'sawthat launch', about: 'right away, using the display until a game opens' },
]

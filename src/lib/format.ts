const pad = (n: number) => String(n).padStart(2, '0')

export function clock(seconds: number) {
  const s = Math.max(0, Math.round(seconds))
  const [h, m] = [Math.floor(s / 3600), Math.floor(s / 60) % 60]
  return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`
}

export function precise(seconds: number, long: boolean) {
  const ms = Math.max(0, Math.round(seconds * 1000))
  const [h, m, s] = [Math.floor(ms / 3.6e6), Math.floor(ms / 6e4) % 60, Math.floor(ms / 1000) % 60]
  return `${long ? `${h}:` : ''}${pad(m)}:${pad(s)}.${String(ms % 1000).padStart(3, '0')}`
}

export function bytes(size: number) {
  if (size >= 1e9) return `${(size / 1e9).toFixed(1)} gb`
  if (size >= 1e6) return `${Math.round(size / 1e6)} mb`
  return `${Math.max(1, Math.round(size / 1e3))} kb`
}

export function timeOfDay(ms: number) {
  return new Date(ms).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })
}

const startOfDay = (ms: number) => new Date(ms).setHours(0, 0, 0, 0)

export function daysAgo(ms: number) {
  return Math.round((startOfDay(Date.now()) - startOfDay(ms)) / 864e5)
}

export function dayName(ms: number) {
  const ago = daysAgo(ms)
  if (ago === 0) return 'today'
  if (ago === 1) return 'yesterday'
  const date = new Date(ms)
  const year = date.getFullYear() === new Date().getFullYear() ? undefined : 'numeric'
  return date.toLocaleDateString(undefined, { weekday: ago < 7 ? 'long' : undefined, day: 'numeric', month: 'long', year })
}

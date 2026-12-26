export const tooltip = (text: string) => (node: HTMLElement) => {
  const [label, key] = text.split('|')
  let tip: HTMLElement | null = null
  let timer = 0

  function show() {
    if (tip) return
    tip = document.createElement('div')
    tip.className = 'tooltip'
    tip.textContent = label
    if (key) tip.append(Object.assign(document.createElement('kbd'), { textContent: key }))
    document.body.append(tip)
    const at = node.getBoundingClientRect()
    const { width, height } = tip.getBoundingClientRect()
    const left = Math.min(Math.max(6, at.left + at.width / 2 - width / 2), innerWidth - width - 6)
    const top = at.top - height - 7 < 4 ? at.bottom + 7 : at.top - height - 7
    tip.style.left = `${left}px`
    tip.style.top = `${top}px`
  }

  function hide() {
    clearTimeout(timer)
    tip?.remove()
    tip = null
  }

  const listeners = {
    pointerenter: () => (timer = window.setTimeout(show, 450)),
    pointerleave: hide,
    pointerdown: hide,
    focus: () => node.matches(':focus-visible') && show(),
    blur: hide,
  }

  node.setAttribute('aria-label', label)
  for (const [name, run] of Object.entries(listeners)) node.addEventListener(name, run)
  return () => {
    hide()
    for (const [name, run] of Object.entries(listeners)) node.removeEventListener(name, run)
  }
}

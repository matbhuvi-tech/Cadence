import { useLayoutEffect, useMemo, useRef, useState } from 'react'

type Group = { id: string; tracks: readonly unknown[]; rowHeight?: number; extraHeader?: number }
type Metrics = { header: number; columns: number; row: number; gap: number }

export function trackLayout(groups: readonly Group[], closed: ReadonlySet<string>, m: Metrics) {
  const offsets = new Float64Array(groups.length + 1)
  for (let i = 0; i < groups.length; i++) {
    const group = groups[i]
    offsets[i + 1] = offsets[i] + m.gap + m.header + (group.extraHeader ?? 0) +
      (closed.has(group.id) ? 0 : m.columns + (group.rowHeight ?? m.row) * group.tracks.length)
  }
  return { groups, offsets, total: offsets[groups.length], m }
}

// Binary search album boundaries, then window rows independently within large albums.
export function trackWindow(layout: ReturnType<typeof trackLayout>, top: number, height: number) {
  const { offsets, total, m } = layout
  const start = Math.max(0, Math.min(top, total - height) - height / 2)
  const end = start + 2 * height
  let lo = 0, hi = offsets.length - 1
  while (lo < hi) {
    const mid = (lo + hi) >>> 1
    if (offsets[mid + 1] <= start) lo = mid + 1
    else hi = mid
  }
  const items = []
  for (let i = lo; i < offsets.length - 1 && offsets[i] < end; i++) {
    const row = layout.groups[i].rowHeight ?? m.row
    const y = offsets[i] + m.header + (layout.groups[i].extraHeader ?? 0) + m.columns
    const count = Math.max(0, (offsets[i + 1] - m.gap - y) / row)
    const first = Math.min(count, Math.max(0, Math.floor((start - y) / row)))
    const last = Math.min(count, Math.max(first, Math.ceil((end - y) / row)))
    items.push({ row, i, first, last, top: offsets[i], height: offsets[i+1] - offsets[i] - m.gap })
  }
  return items
}

export function useTrackWindow(groups: readonly Group[], closed: ReadonlySet<string>, m: Metrics, query: string) {
  const ref = useRef<HTMLDivElement>(null)
  const [view, setView] = useState({ top: 0, height: 800 })
  const layout = useMemo(() => trackLayout(groups, closed, m), [groups, closed, m])
  const saved = useRef(0)
  const lastTop = useRef(0)
  const previous = useRef(query)
  useLayoutEffect(() => {
    const el = ref.current
    if (!el) return
    if (previous.current !== query) {
      if (!previous.current) saved.current = lastTop.current
      previous.current = query
      el.scrollTop = query ? 0 : saved.current
    }
    const update = () => {
      const top = el.scrollTop, height = el.clientHeight || 800
      lastTop.current = top
      setView(old => old.top === top && old.height === height ? old : { top, height })
    }
    update()
    const observer = typeof ResizeObserver === 'undefined' ? null : new ResizeObserver(update)
    observer?.observe(el)
    el.addEventListener('scroll', update, { passive: true })
    return () => { observer?.disconnect(); el.removeEventListener('scroll', update) }
  }, [query, layout])
  return { ref, total: layout.total, items: trackWindow(layout, view.top, view.height) }
}

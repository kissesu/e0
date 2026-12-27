import { memo, type ReactNode } from 'react'

// 只排版模型答复中的文字。HTML、链接和图片保持原文，不创建外部资源或导航。
function inline(line: string, bold = true): ReactNode[] {
  const parts: ReactNode[] = []
  const tokens = bold ? /\x60[^\x60\n]+\x60|\*\*[^*\n].*?\*\*/g : /\x60[^\x60\n]+\x60/g
  let cursor = 0
  for (const match of line.matchAll(tokens)) {
    const [token] = match
    if (match.index > cursor) parts.push(line.slice(cursor, match.index))
    parts.push(token.startsWith('**')
      ? <strong key={match.index}>{inline(token.slice(2, -2), false)}</strong>
      : <code key={match.index}>{token.slice(1, -1)}</code>)
    cursor = match.index + token.length
  }
  if (cursor < line.length) parts.push(line.slice(cursor))
  return parts
}

const item = /^\s*(?:[-+*]|(\d{1,9})[.)])\s+(.+)$/
const heading = /^#{1,6}\s+(.+)$/
const fence = /^\s*\x60{3}/

function cells(line: string) {
  const parts = line.trim().split(/(?<!\\)\|/)
  if (!parts[0]) parts.shift()
  if (!parts.at(-1)) parts.pop()
  return parts.map(part => part.trim().replace(/\\\|/g, '|'))
}

function tableHeader(line: string, separator?: string) {
  if (!separator?.includes('|') || !line.includes('|')) return
  const markers = cells(separator)
  if (!markers.length || !markers.every(value => /^:?-+:?$/.test(value))) return
  const header = cells(line)
  if (header.length !== markers.length) return
  const align = markers.map(value => !value.endsWith(':') ? 'left' : value.startsWith(':') ? 'center' : 'right')
  return { header, align }
}

export const Body = memo(function Body({ text, understanding }: { text: string; understanding?: boolean }) {
  const lines = text.split(/\r?\n/)
  const blocks: ReactNode[] = []
  function title(line: string) {
    return line.match(heading)?.[1] ?? (understanding && /^(已知事实|假设|待确认问题)$/.test(line) ? line : '')
  }
  for (let i = 0; i < lines.length;) {
    const start = i
    const line = lines[i++]
    if (!line.trim()) continue
    if (fence.test(line)) {
      while (i < lines.length && !fence.test(lines[i])) i++
      blocks.push(<pre key={start}><code>{lines.slice(start + 1, i).join('\n')}</code></pre>)
      i++
      continue
    }
    const label = title(line)
    if (label) {
      blocks.push(<strong className="body-heading" key={start}>{inline(label)}</strong>)
      continue
    }
    const table = tableHeader(line, lines[i])
    if (table) {
      i++
      const rows = []
      while (i < lines.length && lines[i].includes('|') && !fence.test(lines[i]) && !title(lines[i])) {
        const values = cells(lines[i])
        if (!values.length || values.length > table.header.length) break
        rows.push(<tr key={i}>{values.map((value, j) =>
          <td key={j} className={table.align[j]}>{inline(value)}</td>)}</tr>)
        i++
      }
      blocks.push(<div key={start} className="body-table">
        <table className="tbl">
          <thead><tr>{table.header.map((value, j) =>
            <th key={j} scope="col" className={table.align[j]}>{inline(value)}</th>)}</tr></thead>
          <tbody>{rows}</tbody>
        </table>
      </div>)
      continue
    }
    const first = line.match(item)
    if (first) {
      const numbered = first[1] != null
      const entries = [<li key={start}>{inline(first[2])}</li>]
      while (i < lines.length) {
        const next = lines[i].match(item)
        if (!next || (next[1] != null) !== numbered) break
        entries.push(<li key={i} value={numbered ? Number(next[1]) : undefined}>{inline(next[2])}</li>)
        i++
      }
      blocks.push(numbered
        ? <ol key={start} start={Number(first[1])}>{entries}</ol>
        : <ul key={start}>{entries}</ul>)
      continue
    }
    while (i < lines.length && lines[i].trim() && !title(lines[i]) && !item.test(lines[i])
      && !fence.test(lines[i]) && !tableHeader(lines[i], lines[i + 1])) i++
    blocks.push(<div key={start}>{inline(lines.slice(start, i).join('\n'))}</div>)
  }
  return <div className="body-text">{blocks}</div>
})

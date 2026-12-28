import { memo, useLayoutEffect, useRef, useState, type ReactNode } from 'react'

// 正文和摘要使用同一套文字处理。链接与图片只显示名称，任何输入都不会创建导航或外部资源。
const internal = /\b(?:ISS|EV)-[\w-]+(?:…|\.{3})?|\b[A-Z]{1,5}-[a-f\d]{8,}(?:…|\.{3})?|\b[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12}\b|\b(?:sha256:[a-f\d]{12,}|(?=[a-f\d]*[a-f])[a-f\d]{12,})\b/gi
const shortHash = /\b(?=[a-f\d]*[a-f])(?=[a-f\d]*\d)[a-f\d]{7,11}\b/gi
const links = /!?\[([^\]\n]*)\]\(((?:[^()\n]|\([^()\n]*\))*)\)/g
const labels: Record<string, string> = {
  conclusion:'结论', evidence:'证据', next:'下一步', next_step:'下一步', next_steps:'下一步', summary:'摘要',
  result:'结果', status:'状态', reason:'原因', method:'方法', expected:'预期', observed:'观察', scope:'范围',
  gaps:'待核对', text:'内容', message:'消息', title:'标题', answer:'答复', plan:'计划', action:'动作',
  risk:'风险', risks:'风险', facts:'事实', assumptions:'假设', questions:'待确认的问题', detail:'说明',
}
function structured(text: string) {
  const value = text.trim()
  if (!value.startsWith('{') && !value.startsWith('[')) return
  try { return JSON.parse(value) as unknown } catch { return }
}

// 编号字段连同字段名一起移入详情。保留数组顺序和字段层级，不输出序列化原文。
function readable(text: string, details?: Set<string>) {
  const hide = (id: string) => { details?.add(id); return '' }
  const clean = (s: string) => s.replace(links, (_, name, url) => {
    if (url) details?.add(url)
    return name || '链接'
  }).replace(internal, hide).replace(shortHash, hide)
  function fields(value: unknown, depth = 0): string {
    if (typeof value === 'string') {
      const nested=structured(value)
      return nested===undefined ? clean(value) : fields(nested, depth+1)
    }
    if (value == null) return '无'
    if (typeof value === 'boolean') return value ? '是' : '否'
    if (typeof value !== 'object') return String(value)
    if (Array.isArray(value)) return value.map(v => fields(v, depth + 1)).filter(Boolean).join('\n')
    return Object.entries(value).map(([key, v]) => {
      if (/(?:^|_)(?:ids?|hash|sha(?:256)?|digest|uuid)$|(?:Id|Hash|Digest)$|^(编号|哈希)$/.test(key)) {
        details?.add(key + '　' + (typeof v === 'object' ? fields(v, depth + 1) : String(v)))
        return ''
      }
      const s = fields(v, depth + 1)
      if (!details || !s) return s
      const label = Object.hasOwn(labels, key) ? labels[key] : clean(key)
      return (depth ? '**' + label + '**　' : '### ' + label + '\n') + s
    }).filter(Boolean).join('\n')
  }
  const value = structured(text)
  if (value !== undefined) return fields(value)
  // 只把闭合、能解析的对象和数组当作字段。引号内的括号、转义字符和普通链接按原意保留。
  const source=text.replace(/^\x60{3}(?:json)?[ \t]*\r?\n([\s\S]*?)^\x60{3}[ \t]*$/gmi,
    (block,inner)=>structured(inner)===undefined?block:inner.trim())
  const out:string[]=[]
  let cursor=0, start=0, depth=0, quoted=false
  for(let i=0;i<source.length;i++){
    const ch=source[i]
    if(!depth){
      if(ch==='\x60'){
        const delimiter=source.startsWith('\x60\x60\x60',i)?'\x60\x60\x60':'\x60'
        const end=source.indexOf(delimiter,i+delimiter.length)
        if(end!==-1)i=end+delimiter.length-1
        continue
      }
      if(ch!=='['&&ch!=='{') continue
      if(ch==='['&&i&&/[\w$\]]/.test(source[i-1]))continue
      start=i
    }else if(quoted){
      if(ch==='\\') i++
      else if(ch==='"') quoted=false
      continue
    }else if(ch==='"'){quoted=true;continue}
    if(ch==='['||ch==='{')depth++
    if((ch!==']'&&ch!=='}') || --depth)continue
    if(ch===']'&&source[i+1]==='(')continue
    const data=structured(source.slice(start,i+1))
    if(data===undefined)continue
    const prefix=clean(source.slice(cursor,start))
    out.push(prefix, prefix&&!prefix.endsWith('\n')?'\n':'', fields(data))
    if(i+1<source.length&&source[i+1]!=='\n')out.push('\n')
    cursor=i+1
  }
  out.push(clean(source.slice(cursor)))
  return out.join('').replace(/^[ \t]*(?:#{1,6}|[-+*]|>|\d+[.)])[ \t]*$/gm,'')
}

function lineText(line: string) {
  return line.trim()
    .replace(/^(?:#{1,6}|>|[-*+]|\d+[.)])\s+/, '').replace(/\*\*|__|~~|\x60/g, '').replace(/\*([^*]+)\*/g, '$1')
    .replace(/^·\s*|\s*·$/, '').trim()
}

export function plainLine(text: string) {
  return lineText(readable(text).split(/\r?\n/).find(s => s.trim()) || '')
}

// 可换行的摘要保留后续行，正文、命令与原始输入不经此转换。
export function plainSummary(text: string) {
  return readable(text).split(/\r?\n/).map(lineText).filter(Boolean).join(' · ')
}

function inline(line: string, bold = true): ReactNode[] {
  const parts: ReactNode[] = []
  const tokens = bold ? /\x60[^\x60\n]+\x60|\*{3}[^*\n].*?\*{3}|\*\*[^*\n].*?\*\*|__.+?__|~~.+?~~|\*[^*\n]+\*/g : /\x60[^\x60\n]+\x60/g
  let cursor = 0
  for (const match of line.matchAll(tokens)) {
    const [token] = match
    if (match.index > cursor) parts.push(line.slice(cursor, match.index))
    parts.push(token.startsWith('`') ? <code key={match.index}>{token.slice(1, -1)}</code>
      : token.startsWith('***') ? <strong key={match.index}><em>{token.slice(3,-3)}</em></strong>
      : token.startsWith('~~') ? <del key={match.index}>{token.slice(2, -2)}</del>
      : token.startsWith('*') && !token.startsWith('**') ? <em key={match.index}>{token.slice(1, -1)}</em>
      : <strong key={match.index}>{inline(token.slice(2, -2), false)}</strong>)
    cursor = match.index + token.length
  }
  if (cursor < line.length) parts.push(line.slice(cursor))
  return parts
}

const item = /^\s*(?:[-+*]|(\d{1,9})[.)])\s+(.+)$/
const heading = /^\s*#{1,6}\s+(.+?)(?:\s+#+)?$/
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

export const Body = memo(function Body({ text, understanding, lines: limit, identifiers }: {
  text: string; understanding?: boolean; lines?: number; identifiers?: Record<string,string | undefined>
}) {
  const details = new Set<string>()
  for (const [key,value] of Object.entries(identifiers ?? {})) if (value) details.add(key + '　' + value)
  const lines = readable(text, details).split(/\r?\n/)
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
    if (/^\s*>/.test(line)) {
      blocks.push(<blockquote key={start}>{inline(line.replace(/^\s*>+\s*/, ''))}</blockquote>)
      continue
    }
    if (/^\s*(?:---+|\*\*\*+|___+)\s*$/.test(line)) {
      blocks.push(<hr key={start}/>)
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
      && !/^\s*(?:>|---|\*\*\*|___)/.test(lines[i]) && !fence.test(lines[i]) && !tableHeader(lines[i], lines[i + 1])) i++
    blocks.push(<div key={start}>{inline(lines.slice(start, i).join('\n'))}</div>)
  }
  const body = <div className="body-text">{blocks}</div>
  return <>
    {limit ? <Preview lines={limit}>{body}</Preview> : body}
    {!!details.size && <details className="body-details"><summary>详情</summary>
      {Array.from(details, value => <div key={value}>{value}</div>)}
    </details>}
  </>
})

function Preview({ lines, children }: { lines: number; children: ReactNode }) {
  const ref = useRef<HTMLDivElement>(null)
  const [long, setLong] = useState(false)
  const [open, setOpen] = useState(false)
  useLayoutEffect(() => {
    const node = ref.current!
    const measure = () => setLong(node.scrollHeight > lines * parseFloat(getComputedStyle(node).lineHeight) + 1)
    const observer = new ResizeObserver(measure)
    observer.observe(node)
    measure()
    return () => observer.disconnect()
  }, [lines])
  return <>
    <div style={!open ? { maxHeight: lines + 'lh', overflow: 'hidden' } : undefined}>
      <div ref={ref}>{children}</div>
    </div>
    {long && <button type="button" className="body-more" aria-expanded={open}
      onClick={() => setOpen(!open)}>{open ? '收起全文' : '展开全文'}</button>}
  </>
}

// 在 24 格画板上绘制。圆头笔画、局部浅填色和实心节点在 13–20 像素下仍可分辨。
const brandPath='M3 21H20.5C20.5 15 17 11 12 11C7 11 3 15 3 21C3 27 6 31 12 31C23 31 19 8 30 8C36 8 39 14 39 20C39 26 36 32 30 32C28 32 27 31 26 30'

export function Logo({ size = 26 }: { size?: number }) {
  return <svg className="logo" width={size} height={size} viewBox="0 0 42 42" aria-hidden="true">
    <path d={brandPath} fill="none" stroke="url(#e0g)" strokeWidth="5.45" strokeLinecap="round" strokeLinejoin="round"/>
  </svg>
}

const bead=(cx:number,cy:number,r=1.55)=><circle cx={cx} cy={cy} r={r} stroke="none" fill="currentColor"/>
const wash={fill:'currentColor',fillOpacity:.13}
const ring=(cx=12,cy=12,r=8.7)=><circle cx={cx} cy={cy} r={r}/>
const glyphs={
  // 对话和定位
  chat:<><path {...wash} d="M3 8c0-3 1.6-4.5 4.5-4.5h9C19.4 3.5 21 5 21 8v5q0 4.5-4.5 4.5H11l-5.8 3 .8-3.7Q3 16 3 13Z"/><path d="M7.5 9h9m-9 3.5h5"/></>,
  send:<><path fill="currentColor" stroke="none" d="M2.48 10.25 19.8 2.4c1.26-.57 2.36.43 1.94 1.85l-5.5 16.68c-.42 1.3-2.05 1.5-2.75.28l-3.7-6.4 7.23-8.05c.31-.36-.1-.78-.46-.5l-8.63 6.96-5.36-.6c-1.27-.14-1.47-1.78-.09-2.37Z"/></>,
  search:<>{ring(10.4,10.4,7.2)}<path d="m15.6 15.6 5.1 5.1M7.2 10a3.4 3.4 0 0 1 3-3"/></>,
  clip:<path d="M9 12.6 15.1 6.5a3.35 3.35 0 0 1 4.8 4.7l-8 8a5.55 5.55 0 1 1-7.85-7.85l8.4-8.4M8.8 12.8c-1.55 1.55.55 3.65 2.1 2.1l5.4-5.4"/>,
  link:<><path d="m10.7 7.2 2.3-2.35A4.4 4.4 0 0 1 19.2 11l-2.4 2.4M13.3 16.8 11 19.15A4.4 4.4 0 0 1 4.8 13l2.4-2.4"/><path d="m8.9 15.1 6.2-6.2" strokeWidth="2.4"/></>,
  quote:<path {...wash} d="M3 12a7 7 0 0 1 6-7v3a4 4 0 0 0-3 3h3v7H3Zm11 0a7 7 0 0 1 6-7v3a4 4 0 0 0-3 3h3v7h-6Z"/>,
  mic:<><rect x="8.5" y="2.5" width="7" height="12" rx="3.5" {...wash}/><path d="M5 11a7 7 0 0 0 14 0m-7 7v3.5M9 22h6"/></>,
  image:<><rect x="3" y="3.5" width="18" height="17" rx="4"/><path {...wash} d="m4 16 4-4 4 3 4.8-5L21 14"/>{bead(8.5,8.2,1.6)}</>,
  film:<><rect x="2.8" y="4" width="18.4" height="16" rx="3"/><path fill="currentColor" stroke="none" d="M9.5 7.8 16.7 12l-7.2 4.2Z"/><path d="M6.1 4v3m11.8-3v3M6.1 17v3m11.8-3v3"/></>,
  bell:<><path {...wash} d="M5 10a7 7 0 0 1 14 0c0 4 2 4.6 2 6.2C21 18 16 18 12 18s-9 0-9-1.8C3 14.6 5 14 5 10Z"/><path d="M10 21q2 1.4 4 0M12 2v1"/></>,
  arrow:<path d="M3.8 12H20M13 5l7 7-7 7"/>,
  right:<path d="m9 5.3 6.7 6.7L9 18.7"/>,
  left:<path d="M15 5.3 8.3 12l6.7 6.7"/>,
  down:<path d="m5.4 9 6.6 6.5L18.6 9"/>,
  up:<path d="m5.4 15 6.6-6.5 6.6 6.5"/>,
  back:<path d="M9 4.5 3.6 10 9 15.5M4 10h9.4c4.8 0 7.1 2.5 7.1 6.8v2.5"/>,
  ext:<><path d="M20 13.8V17q0 3.5-3.5 3.5H7q-3.5 0-3.5-3.5V7.5Q3.5 4 7 4h3.2M13.8 3.5h6.7v6.7"/><path d="M10.5 13.5 20 4"/></>,
  more:<>{bead(5,12,1.8)}{bead(12,12,1.8)}{bead(19,12,1.8)}</>,
  plus:<path d="M4 12h16M12 4v16"/>,
  minus:<path d="M4.5 12h15"/>,
  x:<path d="M5.5 5.5 18.5 18.5m0-13-13 13"/>,
  check:<path d="m3.8 12.5 5.1 5.2L20.3 6.3"/>,
  xc:<>{ring()}<path d="m9.2 9.2 5.6 5.6m0-5.6-5.6 5.6"/></>,
  okc:<>{ring()}<path d="m8 12.2 2.7 2.7 5.6-6"/></>,
  dot:bead(12,12,4),
  // 团队、成员与目标
  user:<>{ring(12,7.3,4)}<path {...wash} d="M4.3 20.5c0-4 2.6-6.2 7.7-6.2s7.7 2.2 7.7 6.2Z"/></>,
  users:<>{ring(9.3,7.9,3.6)}<path {...wash} d="M2.5 20q.2-5.7 6.8-5.7t6.8 5.7Z"/><path d="M15.9 4.8a3.5 3.5 0 0 1 0 6.9m1.7 2.8q4 1.2 4 5.5"/></>,
  net:<><path d="M6 9.5 11 6M13 6l5 3.5M5 14.5l7 4 7-4"/>{ring(12,5,2.6)}{ring(5,12,2.6)}{ring(19,12,2.6)}{bead(12,18.5,2.7)}</>,
  hub:<><path d="M12 8V5m-3.5 9L5 16m10.5-2 3.5 2"/>{ring(12,12,4)}{bead(12,3.6,2.3)}{bead(4,16.9,2.3)}{bead(20,16.9,2.3)}{bead(12,12,1.3)}</>,
  network:<><path d="M6 6 18 18M6 18 18 6M6 6h12L6 18h12"/>{bead(5,5,2.8)}{bead(19,5,2.8)}{bead(5,19,2.8)}{bead(19,19,2.8)}</>,
  sitemap:<><rect x="8.5" y="2.5" width="7" height="5" rx="1.8" {...wash}/><path d="M12 7.5v10M4.5 17v-5h15v5"/>{bead(4.5,18.7,2.6)}{bead(12,18.7,2.6)}{bead(19.5,18.7,2.6)}</>,
  route:<><path d="M6.5 5.5h10.3c4.7 0 4.7 6.5 0 6.5H7.2c-4.7 0-4.7 6.5 0 6.5h10.3"/>{ring(5,5.5,2.3)}{bead(18.8,18.5,3)}</>,
  split:<path d="M12 21v-4.5c0-6 7-5 7-12m-4 3.7 4-4 3 4M5 4.5c0 7 7 6 7 12M2 8l3-4 4 4"/>,
  merge:<><path d="M5 19V5.5M19 19v-3c0-6-14-2-14-9"/>{bead(5,5,2.7)}{bead(5,19,2.5)}{ring(19,19,2.3)}</>,
  lineage:<><path d="M4 19h6a4 4 0 0 0 4-4v-5a5 5 0 0 1 5-5M14 13q0-5-6-5"/>{bead(5,8,2.5)}{bead(19,5,2.5)}{ring(5,19,2.4)}</>,
  branch:<><path d="M6 6v12m0-3c0-4 12-1 12-8"/>{ring(6,5,2.4)}{ring(6,19,2.4)}{bead(18,5,2.85)}</>,
  commit:<>{ring(12,12,4.8)}<path d="M2 12h5.2m9.6 0H22"/>{bead(12,12,1.55)}</>,
  target:<><path d="M20.7 10a9 9 0 1 1-6.6-6.7M16.3 12a4.3 4.3 0 1 1-4.3-4.3M12 12l7.8-7.8M17 7V3m0 4h4"/>{bead(12,12)}</>,
  frame:<><path d="M3 9V6q0-3 3-3h3m6 0h3q3 0 3 3v3m0 6v3q0 3-3 3h-3M9 21H6q-3 0-3-3v-3"/><path {...wash} d="m8.5 12 2.4 2.5L16 9"/></>,
  flag:<><path d="M5 21V4"/><path {...wash} d="M5 5c5-5 10 4 15-1l-2 5 2 5c-5 5-10-4-15 1Z"/></>,
  compass:<>{ring()}<path {...wash} d="m8 16.5 2-6.5 6-2.5-2 6.5Z"/></>,
  home:<><path {...wash} d="M3.5 11.5 12 4l8.5 7.5V18q0 2.5-2.5 2.5H6q-2.5 0-2.5-2.5Z"/><path d="M10 20v-6h4v6"/></>,
  code:<path d="M7.4 6.7 2.5 12l4.9 5.3m9.2-10.6 4.9 5.3-4.9 5.3M14 4l-4 16"/>,
  verify:<><path {...wash} d="M12 2.5q4 2.7 8 3v6.3q0 6.5-8 10Q4 18.3 4 11.8V5.5q4-.3 8-3Z"/><path d="m8.4 11.7 2.7 2.7 4.9-5.1"/></>,
  scan:<><path d="M3.5 8V6q0-2.5 2.5-2.5h2m8 0h2q2.5 0 2.5 2.5v2m0 8v2q0 2.5-2.5 2.5h-2m-8 0H6q-2.5 0-2.5-2.5v-2M3 12h18"/>{bead(12,12,2.8)}</>,
  flask:<><path d="M8.6 3h6.8m-5 0v6l-6 9a1.9 1.9 0 0 0 1.6 3h12a1.9 1.9 0 0 0 1.6-3l-6-9V3"/><path {...wash} d="M7.5 13.5q3-1.4 5.3 0t3.7 0l3 5Q20.5 21 18 21H6q-2.5 0-1.5-2.5Z"/>{bead(12,17,1.1)}</>,
  // 档案、消息板与文稿
  board:<><rect x="3" y="4" width="18" height="15" rx="3.5"/><path d="M8 19v2m8-2v2M7 9h3m4 0h3m-3 4h3"/><path strokeWidth="2.8" d="M7 13h2"/></>,
  archive:<><rect x="2.5" y="3.5" width="19" height="5" rx="1.8" {...wash}/><path d="M4 8.5V17q0 3.5 3.5 3.5h9Q20 20.5 20 17V8.5M9.5 13h5"/></>,
  inbox:<><path d="M3 13 5.5 6Q6 4 8.5 4h7q2.5 0 3 2L21 13"/><path {...wash} d="M3 12h5l2 3h4l2-3h5v5q0 3-3 3H6q-3 0-3-3Z"/></>,
  folder:<><path {...wash} d="M3 7.5q0-3 3-3h4L13 7h5q3 0 3 3v7q0 3-3 3H6q-3 0-3-3Z"/><path d="M3 10h10"/></>,
  layers:<><path {...wash} d="m3 7.3 9-4.4 9 4.4-9 4.4Z"/><path d="m3 12 9 4.4 9-4.4M3 16.6l9 4.5 9-4.5"/></>,
  book:<><path d="M12 6C9 3.7 5.5 4 2.6 4.5v14q5-1.2 9.4 1.3 4.4-2.5 9.4-1.3v-14C18.5 4 15 3.7 12 6Zm0 0v13.5M6 9h2.5M6 13h2.5"/></>,
  doc:<><path d="M14.5 2.5H7q-3 0-3 3v13q0 3 3 3h10q3 0 3-3V8Z"/><path {...wash} d="M14.5 2.5V8H20"/><path d="M8 12h8m-8 4h5"/></>,
  file:<><path {...wash} d="M4.5 6q0-3.5 3.5-3.5h6l5.5 5.6V18q0 3.5-3.5 3.5H8q-3.5 0-3.5-3.5Z"/><path d="M13.5 3v3q0 2.5 2.5 2.5h3M9 16h6"/></>,
  note:<><path d="M3.5 7q0-3.5 3.5-3.5h10q3.5 0 3.5 3.5v7.5l-6 6H7q-3.5 0-3.5-3.5Z"/><path {...wash} d="M14.5 20.5v-6h6"/><path d="M8 8.5h8M8 12h3"/></>,
  receipt:<><path d="M5 21V3l3.5 2L12 3l3.5 2L19 3v18l-3.5-2-3.5 2-3.5-2Z"/><path d="M8.7 9.5h6.6m-6.6 4h3"/>{bead(15,13.5,1.2)}</>,
  log:<><rect x="4.5" y="3" width="16" height="18" rx="3"/><path d="M2.5 8h4m-4 8h4m4-8h6m-6 4h6m-6 4h3"/></>,
  cal:<><rect x="3" y="5" width="18" height="16" rx="3.6"/><path d="M3 10h18M8 3v4m8-4v4"/>{bead(8,15)}{bead(13,15)}</>,
  box:<><path d="m3.5 7 8.5-4.5L20.5 7v10L12 21.5 3.5 17ZM12 12v9"/><path {...wash} d="m3.5 7 8.5 5 8.5-5M8 5l8 4.6"/></>,
  copy:<><rect x="8.5" y="8.5" width="12.5" height="12.5" rx="3" {...wash}/><path d="M15 5q-.7-2-3-2H6Q3 3 3 6v6q0 2.3 2 3"/></>,
  pen:<><path {...wash} d="m4.2 14.9 11-11a3.5 3.5 0 0 1 5 5l-11 11-6.5 1.4Z"/><path d="m13 6.4 4.6 4.6M4.3 14.9 9 19.6"/></>,
  list:<><path d="M9 5.5h12M9 12h12M9 18.5h8"/>{bead(4,5.5)}{bead(4,12)}{bead(4,18.5)}</>,
  grid:<><rect x="3" y="3" width="7" height="7" rx="2.4" {...wash}/><rect x="14" y="14" width="7" height="7" rx="2.4"/><rect x="3" y="14" width="7" height="7" rx="2.4"/><rect x="14" y="3" width="7" height="7" rx="2.4" {...wash}/></>,
  hash:<path d="M9.5 3 6 21M18 3l-3.5 18M4 8.5h17M3 15.5h17"/>,
  broom:<><path d="M14 10 21 3M8 12l4 5M7 20 9 17"/><path {...wash} d="M2 18q4-3 5-6l5-3 4 4-2 5q-6 5-12 0Z"/></>,
  trash:<><path d="M3 6h18M9 6V3h6v3M5 6l1 12q.3 3 3 3h6q2.7 0 3-3l1-12M10 10v7m4-7v7"/></>,
  // 状态、运行与设置
  chart:<><path d="M3 4v13q0 3.5 3.5 3.5H21"/><path strokeWidth="3" d="M8 15v-4m5 4V5m5 10V9"/></>,
  gauge:<><path {...wash} d="M3.6 18a9.5 9.5 0 1 1 16.8 0"/><path d="m12 14 4.4-5.1M7 18h10"/>{bead(12,14,2)}</>,
  clock:<>{ring(12,12,9)}<path d="M12 6.5v5.7l4 2.4"/>{bead(12,12.1,1.3)}</>,
  activity:<path d="M2.5 12h4l3.2-8.5 4.7 17 3.1-8.5h4"/>,
  pulse:<><path d="M2.5 13h4l3-6.5 4.4 11.2L17 11h4.5"/>{bead(9.5,6.5,1.9)}</>,
  signal:<><path d="M8 7a6.5 6.5 0 0 0 0 10m8-10a6.5 6.5 0 0 1 0 10M5 4a10.5 10.5 0 0 0 0 16M19 4a10.5 10.5 0 0 1 0 16"/>{bead(12,12,2.3)}</>,
  eye:<><path d="M2 12q10-14.5 20 0Q12 26.5 2 12Z"/>{ring(12,12,3.1)}</>,
  eyeoff:<path d="m3 3 18 18M9.5 5.3Q16.5 4 22 12l-2.6 3.4m-3.8 2.7Q8 20.5 2 12l3.6-4.5M10 10a3 3 0 0 0 4 4"/>,
  info:<>{ring()}<path d="M10.7 11H12v5h1.6"/>{bead(12,7.5)}</>,
  help:<>{ring()}<path d="M9.2 9c.7-3.5 6-3.2 6 .1 0 2.8-3.2 2-3.2 4.1"/>{bead(12,16.6,1.35)}</>,
  alert:<>{ring(12,12,9)}<path d="M12 7.1v5.7"/>{bead(12,16.8)}</>,
  warn:<><path {...wash} d="M10 4.7q2-3.5 4 0l7.3 13q1.3 2.8-2.1 2.8H4.8q-3.4 0-2.1-2.8Z"/><path d="M12 9v4"/>{bead(12,16.5,1.25)}</>,
  filter:<path d="M3 5.5h18m-15 6.4h12m-9 6.5h6"/>,
  sliders:<><path d="M3 7h3m5 0h10M3 17h10m5 0h3"/>{ring(8.5,7,2.5)}{ring(15.5,17,2.5)}</>,
  spark:<><path {...wash} d="M10 3q1 9 8.5 10Q11 14 10 22q-1-8-8.5-9Q9 12 10 3Z"/><path d="M18.5 2v6m-3-3h6"/></>,
  bolt:<path {...wash} d="M13.7 2 4.2 13.5H11L9.7 22l10-12H13Z"/>,
  zap:<path fill="currentColor" stroke="none" d="M13.5 1.9Q15 1 15 3l-1.4 6H20q1.5 0 .6 1.5l-10.3 11Q9 23 9 21l1.5-7H4q-1.5 0-.5-1.4Z"/>,
  pause:<path strokeWidth="4" d="M8 5v14m8-14v14"/>,
  play:<path {...wash} d="M6 5.5q0-2 2-.9l12 6.5q1.6.9 0 1.8L8 19.4q-2 1.1-2-.9Z"/>,
  stop:<rect x="4.5" y="4.5" width="15" height="15" rx="4" {...wash}/>,
  power:<path d="M12 2.6v9.2M7.1 5.2a8.7 8.7 0 1 0 9.8 0"/>,
  refresh:<path d="M20 5v5h-5M4 19v-5h5M4.5 9.6a8 8 0 0 1 15.2-.6m-.2 5.4a8 8 0 0 1-15.2.6"/>,
  repeat:<path d="m16 2.5 4.5 4.3L16 11m-8 2-4.5 4.2L8 21.5M4 10.5q0-4 4-4h12M20 13.5q0 4-4 4H4"/>,
  replay:<><path d="M3.5 4v5H9M4 9a8.7 8.7 0 1 1-.4 6"/><path fill="currentColor" stroke="none" d="M10 8.3 16.4 12 10 15.7Z"/></>,
  loop:<path d="M12 12c-8.5-14-15 8-5 5 4-1 6-9 10-10 10-3 3.5 19-5 5Z"/>,
  swap:<path d="M3.5 7.5h17l-4-4m4 13h-17l4 4"/>,
  scale:<path d="M8 3H3v5m13-5h5v5M8 21H3v-5m13 5h5v-5M3 3l6 6m12 12-6-6M3 21l6-6M21 3l-6 6"/>,
  // 客户端、连接与权限
  cpu:<><rect x="5" y="5" width="14" height="14" rx="3" {...wash}/><rect x="9" y="9" width="6" height="6" rx="1.5"/><path d="M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3"/></>,
  db:<><ellipse cx="12" cy="6" rx="8.3" ry="3.5" {...wash}/><path d="M3.7 6v12a8.3 3.5 0 0 0 16.6 0V6M3.7 12a8.3 3.5 0 0 0 16.6 0"/></>,
  dl:<><path d="M12 3v12m-5-5 5 5 5-5M3 16v2q0 3 3 3h12q3 0 3-3v-2"/></>,
  download:<path d="M12 3v13m-5-5 5 5 5-5M5 21h14"/>,
  upload:<path d="M12 16V3m-5 5 5-5 5 5M4 15v3q0 3 3 3h10q3 0 3-3v-3"/>,
  finger:<path d="M4 9a8.2 8.2 0 0 1 16 2m-3 7V11a5 5 0 0 0-10 0c0 3.6-.2 5-1.5 6.7M12 10c0 5-.6 7.7-2.2 10.5M4 13v1m10.5 2q0 3-.8 5M20 14v1"/>,
  globe:<>{ring(12,12,9)}<ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/></>,
  hand:<path {...wash} d="M7.5 13V6.2a1.7 1.7 0 1 1 3.4 0V10 4a1.7 1.7 0 1 1 3.4 0v6-4.5a1.7 1.7 0 1 1 3.4 0V11 8.1a1.7 1.7 0 0 1 3.4 0V14c0 5-3.2 7.5-7.4 7.5-4.7 0-6.4-2.4-9-6l-1.5-2a1.9 1.9 0 0 1 3-2.2Z"/>,
  hex:<><path {...wash} d="m12 2 8.8 5v10L12 22l-8.8-5V7Z"/><path d="m8.4 14 3.6-6 3.6 6Z"/></>,
  key:<><path d="M10 15.2A6.4 6.4 0 1 1 14 18l-3 3H7v-3H3v-3Z" transform="rotate(-12 12 12)"/>{bead(16,8,1.7)}</>,
  lock:<><path d="M7.3 10V7a4.7 4.7 0 0 1 9.4 0v3"/><rect x="4.5" y="10" width="15" height="11" rx="3.5" {...wash}/><path d="M12 14v3"/></>,
  plug:<path d="M5 9v2a7 7 0 0 0 14 0V9ZM8.5 3v6m7-6v6M12 18v3"/>,
  unplug:<path d="m2.8 2.8 18.4 18.4M8.5 3v2m7-2v6m-3 0H19v2q0 1.7-.8 3M6 9H5v2a7 7 0 0 0 10.7 6M12 18v3"/>,
  shield:<path {...wash} d="M12 2.5q4 2.7 8.2 3v6c0 5-3.5 8.4-8.2 10-4.7-1.6-8.2-5-8.2-10v-6q4.2-.3 8.2-3ZM12 3v18"/>,
  shieldok:<><path d="M12 2.5q4 2.7 8.2 3v6c0 5-3.5 8.4-8.2 10-4.7-1.6-8.2-5-8.2-10v-6q4.2-.3 8.2-3Z"/><path d="m8 11.7 2.7 2.8 5.5-5.7"/></>,
  win:<><rect x="2.5" y="4" width="19" height="16" rx="3.5"/><path d="M3 10h18M9 10v10"/>{bead(6,7,1)}{bead(9.5,7,1)}</>,
}

export type IconName = keyof typeof glyphs | 'e0'

export function Icon({ name, size = 16, weight = 1.85 }: { name: IconName; size?: number; weight?: number }) {
  if(name==='e0')return <Logo size={size}/>
  return <svg data-icon={name} width={size} height={size} viewBox="0 0 24 24" fill="none" stroke="currentColor"
    strokeWidth={weight} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">{glyphs[name]}</svg>
}

const TONES={
act:'修复中 构建中 正在换版 正在回退 换版后观察 重建旧版 准备工作副本 正在收束 推进中 按目标推进 执行中 复核中 协作中 工作中 已发出 实测中 独立运行 尝试创造 跨轮复验 建立协作 采集中 进行中 补齐中 核对成果 核对预期 已接手 交接中 重组中 交流结果 交接工作 检查权限 收到回执 原例验证 接入工作 核对内容 单轮评价 跨领域检验',
ok:'已解决 已采用 已达成 确认成功 获益有据 效果有据 后续默认使用 确认使用 自主复用 验证通过 有据 真实完成 一致 正常 支持 允许 有效 已批准 通过 限定结论',
bad:'未通过 验证失败 构建失败 权限拒绝 需要修正 未解决 不允许 差异 已拒绝 不支持',
unk:'结果未知 证据不足 贡献未明 验证未决 等待新证据 理解存疑 未知 宿主未留存 待对照',
warn:'条件不可比 部分支持 延迟 已断开',
hum:'待人类决定 等待决定 待确认 人工暂停 待你决定',
wait:'已立项 收集中 等待换版 等待回退 等待资源 待接手 暂时空闲 可接手 待创建 计划中 排队中 已暂停',
end:'已回退 已取代 已停止 已释放 已停用 已取消 已弃用 停止沿用 无需新群 已终止 已撤回 已并入 未使用'};

const symbols: Record<string, IconName> = {
  ok: 'check', bad: 'x', unk: 'help', warn: 'alert', hum: 'user', wait: 'clock', end: 'minus',
}
const tones = new Map<string, string>([
  ['已收件', 'act'], ['有结果', 'act'], ['已验证', 'ok'], ['已保存', 'ok'],
  ['已交给模型', 'act'], ['已有分析结果', 'ok'], ['已撤销', 'end'],
  ['形成候选', 'act'], ['旧版本', 'end'],
])
for (const [name, list] of Object.entries(TONES)) {
  list.split(' ').forEach(state => tones.set(state, name))
}

export function Chip({ state, label, small }: { state: string; label?: string; small?: boolean }) {
  const tone = tones.get(state) ?? 'neu'
  const icon = symbols[tone]
  const color = ({act:'acc',bad:'err',hum:'ask',warn:'ask',end:'wait',neu:'wait'} as Record<string,string>)[tone] || tone
  return <span className={['chip', color, small && 'sm'].filter(Boolean).join(' ')}>
    {icon ? <Icon name={icon} size={12} weight={2.2}/> : <i className="d"/>}
    {label || (state === '待你决定' ? '待决定' : state)}
  </span>
}

// 一个窗口只用一个提示浮层。图表和画布保留各自带实时数据的 #hov。
export function installTips(){
  const tip=document.createElement('div')
  tip.id='e0-tip'
  tip.popover='manual'
  tip.setAttribute('role','tooltip')
  let owner:HTMLElement|undefined
  let title:string|null=null
  const hide=()=>{
    if(tip.matches(':popover-open'))tip.hidePopover()
    tip.remove()
    if(owner&&title!==null&&owner.getAttribute('title')==='')owner.setAttribute('title',title)
    title=null
    owner=undefined
  }
  const show=(event:Event)=>{
    const target=event.target
    if(!(target instanceof Element)||event instanceof FocusEvent&&!target.matches(':focus-visible'))return
    const anchor=target.closest<HTMLElement>('[data-tip],[title]')
    if(anchor===owner)return
    hide()
    if(!anchor)return
    const text=anchor.dataset.tip||anchor.title
    if(!text)return
    owner=anchor
    // 悬停期间阻止浏览器再显示一份延迟提示，离开时恢复原有名称。
    title=anchor.getAttribute('title')
    if(title!==null)anchor.title=''
    if(target.closest('[data-hint],[data-scene-tip]'))return
    if(!anchor.dataset.tip&&anchor.innerText?.trim().startsWith(text)&&
      ![anchor,...anchor.querySelectorAll<HTMLElement>('*')].some(el=>el.scrollWidth>el.clientWidth+1||el.scrollHeight>el.clientHeight+1))return
    tip.textContent=text
    ;(anchor.closest('dialog[open]')??document.body).append(tip)
    tip.showPopover()
    const r=anchor.getBoundingClientRect(),w=tip.offsetWidth,h=tip.offsetHeight
    tip.style.left=Math.max(10,Math.min(innerWidth-w-10,r.x+(r.width-w)/2))+'px'
    tip.style.top=Math.max(8,r.top>=h+16?r.top-h-8:Math.min(innerHeight-h-8,r.bottom+8))+'px'
  }
  const leave=(event:PointerEvent|FocusEvent)=>{
    if(owner&&!(event.relatedTarget instanceof Node&&owner.contains(event.relatedTarget)))hide()
  }
  document.addEventListener('pointerover',show,true)
  document.addEventListener('pointerout',leave,true)
  document.addEventListener('focusin',show,true)
  document.addEventListener('focusout',leave,true)
  for(const type of ['pointerdown','scroll','keydown','close'])document.addEventListener(type,hide,true)
  window.addEventListener('blur',hide)
  window.addEventListener('resize',hide)
}

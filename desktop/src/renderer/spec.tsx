import {useLayoutEffect,useRef,useState} from 'react'
import {Check,color,Row,Section,Tile,Toggle,vars} from './kit'
import {Icon,Logo} from './icons'
import {Story} from './story'

const swatches=[
  ['墨','#15243e','正文、标题'],['次墨','#3a4b66','次要文字'],['静音','#6c809e','说明、时间'],['淡','#9aa9bf','占位、禁用'],
  ['线','#e3eaf5','分隔'],['强调','#2b64fa','可点、选中、进行中'],['完成','#1d9a62','通过、已生效'],
  ['待决定','#c97a12','需要人类决定、等待'],['等待','#5f6f88','暂停、等待资源'],['错误','#c8463d','被推翻、失败、纠正'],
  ['紫','#6a4ce2','指纹、版本、能力'],
]
function Part({name,text}:{name:string;text:string}){
  return <div className="vsec"><h2>{name}</h2><p>{text}</p></div>
}
export function Spec({close}:{close:()=>void}) {
  const ref=useRef<HTMLDialogElement>(null)
  useLayoutEffect(()=>{
    const el=ref.current!
    el.showModal()
    return ()=>el.close()
  },[])
  const [network,toggle]=useState(true)
  const [overage,flip]=useState(false)
  const [feedback,choose]=useState('')
  return <dialog aria-label="设计规范" className="guide" ref={ref} onCancel={e=>{e.preventDefault();close()}}>
    <div id="vw" className="spec">
      <div className="vtop"><Logo size={30}/><b>e0 <span>Next</span></b><span className="idf">设计规范</span>
        <button className="ghost vis" style={{marginLeft:'auto'}} onClick={close} aria-label="关闭设计规范"><Icon name="x"/></button></div>
      <p className="vsub">界面样式在 <code>design.css</code>，共用部件在 <code>kit.tsx</code>。下方的部件可试用，示例数据只用于说明。</p>
      <Part name="颜色" text="界面底色是冰湖背景上的半透明白。状态色只表达状态，并且总配文字或图标"/>
      <div className="swg">{swatches.map(([name,value,description])=>
        <div className="sw" key={name} style={vars({'--c':value})}><i/><b>{name}</b><code>{value}</code><br/><small>{description}</small></div>)}</div>
      <Part name="文字" text="系统字体（-apple-system、PingFang SC），数字等宽对齐"/>
      <div className="rule"><ul><li>正文 13–14px，行高 1.5–1.65。卡片标题 17px。目标与群名 14px 650。</li>
        <li>原始标识（模型、思考深度、会话号、路径）用等宽字体，旁边配中文说明。</li>
        <li>中文自然断行。长句用 <code>word-break: keep-all; overflow-wrap: anywhere</code>，不在词中间折断。</li></ul></div>
      <Part name="部件" text="对象就是入口。用卡片和贝塞尔连线，不用圆形"/>
      <div className="demo">
        {(['xs','sm','','lg','xl'] as const).map(size=><Tile icon="spark" key={size} size={size}/>)}<Tile icon="spark" solid size="lg"/>
        {Object.entries({ok:'完成',ask:'待决定',wait:'等待',err:'被推翻',acc:'进行中',vio:'指纹',unk:'未知'}).map(([k,v])=>
          <span key={k} className={'chip '+k}>{v}</span>)}
        {[['决定',color.green],['纠正',color.red],['交接','#6f8fd8']].map(([k,c])=><span className="kd" style={vars({'--c':c})} key={k}>{k}</span>)}
        <Toggle label="联网示例" on={network} change={()=>toggle(!network)}/>
        <Toggle label="付费超额示例" on={overage} change={()=>flip(!overage)}/>
        {['主按钮','按钮','文字按钮'].map((label,i)=><button key={label} style={{margin:0}} className={['btn solid','btn','ghost vis'][i]}
          onClick={()=>choose(label+'已按下')}>{label}</button>)}<span className="idf">{feedback||'示例'}</span>
      </div>
      <div style={{height:12}}/>
      <div className="demo col" style={{maxWidth:420}}>
        <Section title="卡片分区" count={3}>
          <Row icon="shield" label="记录复核群" sub="原条件复跑与记录核对" badge={<span className="pct">72%</span>} c={color.teal}/>
          <Check ok={network}>联网 · 只对本目标</Check><Check ok={overage}>付费超额</Check><Check>自主复用 · 未知</Check></Section>
        <Section title="来龙去脉"><Story steps={[{label:'原话',text:'帮我看看导出的记录有没有断档',icon:'chat',c:'#3a4b66'},
          {label:'负责',text:'记录复核群复跑',icon:'route',c:color.teal},{label:'纠正',text:'第 14 条和第 15 条之间的摘要不对',icon:'flag',c:color.red,kind:'err'}]}/></Section>
      </div>
      <Part name="交互" text="点什么讲什么，逐层返回"/>
      <div className="rule"><ul>
        <li>画布对象、卡片里的对象都能点。</li><li>用卡片顶部的返回按钮、Esc、⌘[ 或鼠标侧键逐层返回。</li>
        <li>⌘K 搜索或前往，⌘ + 滚轮缩放，滚轮和拖动平移。</li>
        <li>收窄授权立即生效。放宽和其他四类改动先看差异，再用指纹确认。</li>
        <li>列表先给几条，再按 30 条一页展开，并写明共多少条。</li>
        <li>媒体可选择、拖入、粘贴，每条最多 6 件、合计 32 MiB。</li>
      </ul></div>
      <Part name="动效" text="系统要求减少动态效果时关闭"/>
      <div className="rule"><ul>
        <li>连线上的光点表示真实的消息流向。新消息沿路径从发送方流到接收方，到达时卡片轻弹。</li>
        <li>卡片切换 0.42–0.45s，前进从右进、返回从左进。弹簧曲线 <code>cubic-bezier(.3,1.35,.5,1)</code> 只用在小部件。</li>
        <li>进行中的进度条有流光，等待的状态点闪烁。静态截图时关闭全部动效。</li>
      </ul></div>
      <Part name="文案" text="直接、具体"/>
      <div className="rule"><ul>
        <li>界面不出现第二人称，称呼一律用首次设置的称呼。</li><li>不知道就写「未知」「未上报」「无法核对」。</li>
        <li>只有真实阻塞才出现状态条。不放未读角标。</li>
        <li>先后关系用卡片和贝塞尔曲线表达，不排成按时刻展开的轴线。</li>
        <li>账号只显示身份摘要和订阅类型，不显示邮箱。</li></ul></div>
    </div>
  </dialog>
}

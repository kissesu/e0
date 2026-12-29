// 所有页面只接收颜色、效果和已复制的位图，文件路径始终留在主进程。
export const defaultLook={
  theme:'light' as 'light'|'dark',bgColor:'#e7eff8',bgBlur:30,panelColor:'#ffffff',panelAlpha:82,panelBlur:26,
}
export type Look=typeof defaultLook
export type Picture='lake'|'none'|'custom'
export interface Appearance extends Look {
  picture:Picture
  data?:{bytes:ArrayBuffer;type:string}
}
export type EditLook=Partial<Look>&{picture?:'lake'|'none';reset?:true}
export interface AppearanceReader {
  appearance:()=>Promise<Appearance>
  onAppearance:(fn:(value:Appearance)=>void)=>()=>void
}
export function preferences(input:Record<string,unknown>,base:Look=defaultLook):Look {
  const color=(name:'bgColor'|'panelColor')=>{
    const value=input[name]??base[name]
    if(typeof value!=='string'||!/^#[0-9a-f]{6}$/i.test(value))throw new Error('颜色格式无效')
    return value.toLowerCase()
  }
  const number=(name:'bgBlur'|'panelAlpha'|'panelBlur',low=0,high=40)=>{
    const value=input[name]??base[name]
    if(typeof value!=='number'||!Number.isInteger(value)||value<low||value>high)throw new Error('外观数值超出范围')
    return value
  }
  const theme=input.theme??base.theme
  if(theme!=='light'&&theme!=='dark')throw new Error('主题无效')
  return {theme,bgColor:color('bgColor'),bgBlur:number('bgBlur'),panelColor:color('panelColor'),
    panelAlpha:number('panelAlpha',55,100),panelBlur:number('panelBlur')}
}

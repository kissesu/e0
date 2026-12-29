import {app,dialog,nativeImage,nativeTheme,type BrowserWindow,type WebContents,type NativeImage} from 'electron'
import {mkdirSync,readFileSync,renameSync,writeFileSync} from 'node:fs'
import {readFile,stat,unlink} from 'node:fs/promises'
import {execFile} from 'node:child_process'
import {randomUUID} from 'node:crypto'
import {extname,join} from 'node:path'
import {promisify} from 'node:util'
import {defaultLook,preferences,type Appearance} from './appearance-api'

const limit=20*1024*1024
const run=promisify(execFile)
function average(image:NativeImage) {
  if(image.isEmpty())throw new Error('无法解码该图片，请选择完整的图片文件')
  const [b,g,r]=image.resize({width:1,height:1,quality:'best'}).toBitmap()
  return '#'+[r,g,b].map(n=>n.toString(16).padStart(2,'0')).join('')
}
function mime(bytes:Buffer){
  if(bytes.subarray(0,3).toString('hex')==='ffd8ff')return 'jpeg'
  if(bytes.subarray(0,8).toString('hex')==='89504e470d0a1a0a')return 'png'
  if(bytes.toString('ascii',0,4)==='RIFF'&&bytes.toString('ascii',8,12)==='WEBP')return 'webp'
  throw new Error('请选择 JPG、PNG、WebP 或 HEIC 图片')
}
function picture(data:Buffer){
  const kind=mime(data)
  const value={type:'image/'+kind,bytes:Uint8Array.from(data).buffer}
  return {value,kind,color:average(nativeImage.createFromBuffer(data))}
}

// 只在切换图片时传输一次位图。调节滑杆与改色只传轻量配置，落盘合并到一次原子替换。
export class PersonalAppearance {
  private dir:string
  private profile:string
  private lake=average(nativeImage.createFromPath(join(__dirname,'ice-lake.jpg')))
  private prefs:Appearance={...defaultLook,picture:'lake'}
  private file?:string
  private data?:Appearance['data']
  private customColor?:string
  private recipients=new Set<WebContents>()
  private pending?:NodeJS.Timeout
  private selection=0

  constructor(directory:string){
    this.dir=join(directory,'appearance')
    this.profile=join(this.dir,'profile.json')
    try{
      const p=JSON.parse(readFileSync(this.profile,'utf8'))
      if(p.picture==='custom'&&/^background-[0-9a-f-]{36}\.(jpeg|png|webp)$/.test(p.file)){
        const image=picture(readFileSync(join(this.dir,p.file)))
        this.data=image.value
        this.customColor=image.color
        this.file=p.file
      }
      this.prefs={...preferences(p),picture:this.file?'custom':p.picture==='none'?'none':'lake'}
    }catch{/* 首次启动、格式错误或外部移除图片时使用默认冰湖。 */}
    nativeTheme.themeSource=this.prefs.theme
    app.on('before-quit',()=>{if(this.pending)this.flush()})
  }
  get color(){
    return this.prefs.picture==='none'?this.prefs.bgColor:this.customColor??this.lake
  }
  read(target:WebContents){
    if(!this.recipients.has(target)){
      this.recipients.add(target)
      target.once('destroyed',()=>this.recipients.delete(target))
    }
    return {...this.prefs,data:this.data}
  }
  private save(){
    clearTimeout(this.pending)
    this.pending=undefined
    mkdirSync(this.dir,{recursive:true,mode:0o700})
    const temp=this.profile+'.'+randomUUID()
    writeFileSync(temp,JSON.stringify({...this.prefs,file:this.file}),{mode:0o600,flag:'wx'})
    try{renameSync(temp,this.profile)}
    catch(err){void unlink(temp).catch(()=>{});throw err}
  }
  private flush(){
    try{this.save()}
    catch{console.error('无法保存外观设置，请检查个人资料目录的可用空间。')}
  }
  private change(prefs:Appearance,image?:ReturnType<typeof picture>&{file:string}){
    const previous=this.file
    const changed=previous!==(prefs.picture==='custom'?image?.file??previous:undefined)
    const last={prefs:this.prefs,data:this.data,color:this.customColor}
    if(changed){
      this.file=image?.file
      this.data=image?.value
      this.customColor=image?.color
    }
    this.prefs=prefs
    if(changed||!this.pending){
      try{this.save()}catch(err){
        this.file=previous
        this.prefs=last.prefs
        this.data=last.data
        this.customColor=last.color
        if(image)void unlink(join(this.dir,image.file)).catch(()=>{})
        throw err
      }
      if(changed&&previous)void unlink(join(this.dir,previous)).catch(()=>{})
    }
    if(last.prefs.theme!==prefs.theme)nativeTheme.themeSource=prefs.theme
    clearTimeout(this.pending)
    this.pending=setTimeout(()=>this.flush(),150)
    for(const target of this.recipients)if(!target.isDestroyed())
      target.send('appearance:changed',{...prefs,data:changed?this.data:undefined})
  }
  edit(patch:Record<string,unknown>){
    if(patch.reset===true||patch.picture!==undefined)this.selection++
    if(patch.reset===true)return this.change({...defaultLook,picture:this.prefs.picture,bgColor:this.prefs.bgColor})
    const picture=patch.picture??this.prefs.picture
    if(picture!=='lake'&&picture!=='none'&&!(picture==='custom'&&this.file))throw new Error('背景图无效')
    this.change({...preferences(patch,this.prefs),picture})
  }
  async choose(owner:BrowserWindow){
    const selection=++this.selection
    const chosen=await dialog.showOpenDialog(owner,{title:'选择背景图',properties:['openFile'],
      filters:[{name:'图片',extensions:['jpg','jpeg','png','webp','heic']}]})
    const path=chosen.filePaths[0]
    if(chosen.canceled||!path||owner.isDestroyed()||selection!==this.selection)return
    const ext=extname(path).toLowerCase()
    if(!['.jpg','.jpeg','.png','.webp','.heic'].includes(ext))throw new Error('请选择 JPG、PNG、WebP 或 HEIC 图片')
    const info=await stat(path)
    if(!info.isFile()||info.size>limit)throw new Error('请选择不超过 20 MB 的图片')
    mkdirSync(this.dir,{recursive:true,mode:0o700})
    let data=await readFile(path)
    if(data.length>limit)throw new Error('请选择不超过 20 MB 的图片')
    if(ext==='.heic'||(mime(data)==='webp'&&nativeImage.createFromBuffer(data).isEmpty())){
      // 系统 ImageIO 在导入时转码。WebP 仅在 Electron 本机解码器不可用时才转。
      const temp=join(this.dir,randomUUID()+'.jpg')
      try{
        await run('/usr/bin/sips',['-s','format','jpeg','-s','formatOptions','92',path,'--out',temp],{timeout:20000})
        data=await readFile(temp)
      }catch{throw new Error('无法转换这张图片，请检查文件是否完好')}
      finally{await unlink(temp).catch(()=>{})}
    }
    if(owner.isDestroyed()||selection!==this.selection)return
    const image=picture(data)
    const file='background-'+randomUUID()+'.'+image.kind
    writeFileSync(join(this.dir,file),data,{mode:0o600,flag:'wx'})
    this.change({...this.prefs,picture:'custom'},{file,...image})
  }
}

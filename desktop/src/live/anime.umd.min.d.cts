// 本地 MIT 发行包在群卡里用到的动画接口。
interface Motion {revert():void; cancel():void}
declare const anime:{
  animate(target:object, props:Record<string,unknown>):Motion
  cubicBezier(x1:number,y1:number,x2:number,y2:number):(progress:number)=>number
  stagger(ms:number, options?:{start:number}):unknown
  spring(options:{bounce:number;duration:number}):unknown
  scrambleText(options:{text:string;chars:string;cursor:string;settleDuration:number;revealRate:number}):unknown
}
export = anime

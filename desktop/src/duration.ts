// 区间统一取相邻的两个单位。时钟和日期仍按当地时间显示。
export function elapsed(ms:number) {
  const seconds=Math.max(0,Math.floor(ms/1000))
  const hours=Math.floor(seconds/3600), minutes=Math.floor(seconds/60)%60
  if(hours)return hours+'h'+(minutes?minutes+'m':'')
  if(minutes)return minutes+'m'+(seconds%60?seconds%60+'s':'')
  return ms>0&&ms<1000?'<1s':seconds+'s'
}

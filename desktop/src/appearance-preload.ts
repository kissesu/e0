import {ipcRenderer} from 'electron'
import type {Appearance,AppearanceReader} from './appearance-api'

export function reader(scope:'workspace'|'monitor'|'research'):AppearanceReader {
  return {
    appearance:()=>ipcRenderer.invoke(scope+':appearance',{}),
    onAppearance:fn=>{
      const changed=(_e:Electron.IpcRendererEvent,value:Appearance)=>fn(value)
      ipcRenderer.on('appearance:changed',changed)
      return ()=>{ipcRenderer.removeListener('appearance:changed',changed)}
    }
  }
}

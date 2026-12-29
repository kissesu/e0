import type { Service } from './client'
import type { ResearchNavigate, ResearchView } from './research-api'
import { studyResults, type StudySummary } from './research-summary'

type Params = Record<string, unknown>
function text(value: unknown) {
  if (typeof value !== 'string' || /[\r\n\x00]/.test(value)) throw new Error('研究对象无效')
  return value
}

export function researchNavigation(p: Params): ResearchNavigate {
  const target: ResearchNavigate = {}
  if (p.page === 'compare' || p.page === 'rounds' || p.page === 'domains' || p.page === 'conditions') target.page = p.page
  for (const key of ['study_id','experiment_id','domain'] as const) {
    if (p[key] !== undefined) target[key] = text(p[key])
  }
  if (typeof p.round === 'number' && Number.isSafeInteger(p.round) && p.round > 0) target.round = p.round
  return target
}

export function researchReader(service: Service) {
  // 目录仅传已公布研究的聚合数字。按发表摘要复用，切换研究时仍重新核对原报告。
  const summaries=new Map<string,StudySummary>()
  const read=(study_id?:string)=>service.request<ResearchView>('view.read',{scope:'research',study_id})
  return async (p: Params)=>{
    const view=await read(researchNavigation(p).study_id)
    for(const study of view.studies){
      if(!study.hash)continue
      if(!summaries.has(study.hash)){
        const report=study.id===view.study_id?view:await read(study.id)
        summaries.set(study.hash,studyResults(report).summary)
      }
      study.summary=summaries.get(study.hash)
    }
    return view
  }
}

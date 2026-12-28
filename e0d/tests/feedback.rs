//! 桌面回归的历史样本。只在带一次性标记、尚无数据的测试目录内创建。
use anyhow::Result;
use e0d::db::{event, now};
use rusqlite::params;
use serde_json::json;
#[path = "study/scratch.rs"]
mod scratch;

#[test]
#[ignore = "由桌面三尺寸验收单独启动"]
fn workspace_history() -> Result<()> {
    let store = scratch::fresh()?;
    // 穿线专项在相同基底上布局六个在做的群，第一行与第三行直接通信。
    let scenario = std::env::var("E0_HISTORY_CASE").unwrap_or_default();
    let crossing = matches!(scenario.as_str(), "cross" | "cross-empty");
    let rich = scenario != "cross-empty";
    let active = if crossing { 6 } else { 2 };
    let at = now() - 600_000;
    store.write(|db| {
        let name = "修复排期与多端交付核对 · 本周桌面工作区实际体验回访";
        db.execute("INSERT INTO goals(id,name,goal,grant_json,origin_id,created_at,updated_at) VALUES('plan',?1,'逐一确认窗口布局、导出结果和回访记录','{\"roots\":[]}','first',?2,?2)", params![name,at])?;
        db.execute("INSERT INTO messages(id,at,goal_id,role,text,kind) VALUES('first',?,'plan','human','整理本周回访，再独立核对交付质量。','message')",[at])?;
        for (kind,text) in [("goal","逐一确认窗口布局、导出结果和回访记录"),("grant",r#"{"roots":[]}"#)]{
            db.execute("INSERT INTO revisions(goal_id,kind,rev,text,created_at,message_id,member_id) VALUES('plan',?,1,?,?,'first','human')",params![kind,text,at])?;
        }
        event(db,"goal.created","","co-1",json!({"goal_id":"plan","name":name,"goal_rev":1}))?;
        for i in 0..(if rich {81} else {0}) {
            let t = format!("turn-{i}");
            let start = at - (81-i) * 780_000;
            let topic = ["标题栏间距","交付清单","字体大小","缓存用量","页面加载","搜索结果"][i as usize % 6];
            let title = format!("请复核第 {} 份记录，确认{topic}的修复结果。",i+1);
            let answer = format!("**{topic}已核对**\n\n三种窗口下均已完成复查。\n\n- 对照了原始记录\n- 已把结论写入第 {} 份交付清单",i+1);
            db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot,cleaned,progress) VALUES(?1,?1,'','core','co-1',?2,?3,'done',?4,?5,'human','{}',1,'已交付')",params![t,format!("h-{i}"),title,start,start+720000])?;
            for (prefix,role,m,text,dt) in [("h","human","",title.as_str(),0),("a","host","co-1","已收到，协调者已接手。",1000),("b","core","en-1","已核对原始记录，正在检查变更。",120000),("c","core","ve-1","复核已完成，正在整理交付清单。",540000),("d","core","co-1",answer.as_str(),720000)] {
                db.execute("INSERT INTO messages(id,at,task_id,member_id,role,text,kind) VALUES(?,?,?,?,?,?,'message')",params![format!("{prefix}-{i}"),start+dt,t,m,role,text])?;
            }
            if i>64 {
                db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job) VALUES(?,?,'','en-1','co-1',?,?,'result',?)",
                   params![format!("hand-{i}"),t,json!({"结论":format!("**{topic}** 已核对"),"证据":"三档窗口尺寸下逐项比对","下一步":"汇总本周回访"}).to_string(),start+520000,t])?;
            }
            event(db,"message.delivered",&t,"co-1",json!({"message_id":format!("d-{i}")}))?;
        }
        for n in 0..active+(if rich {10} else {0}) {
            let g=format!("unit-{n}");
            let label=match n {0=>"修复工作区布局",1=>"交付复核群",2..=4=>"修复：标题栏间距",5=>"修复：窗口边缘",6=>"修复：搜索重复",7=>"修复：文章换行",8=>"修复：签名提示",9=>"复跑：布局核对",10=>"复跑：导出结果",_=>"复跑：主窗口启动"};
            let status=if n<active {"active"}else{"released"};
            let t=format!("unit-job-{n}");
            let mission=if n==1 {"独立检查三档尺寸的窗口，核对交付清单与实际记录"}else{"核对各窗口的卡片间距和文字起点，保留复核结果"};
            db.execute("INSERT INTO groups(id,name,goal_id,creator,status,temporary,mission,exit_when,workspace,created_at) VALUES(?,?,'plan','core',?,1,?,'核对清单后交付',?,?)",params![g,label,status,mission,store.root.join("work").join(&g).to_string_lossy(),at+n])?;
            db.execute("INSERT INTO group_lifecycle(group_id,stage,task_id,author_id,reason,work_scope,steward,updated_at) VALUES(?,?,?,'co-1','交付清单已留存','本周回访','core',?)",params![g,if n<active{"ready"}else{"released"},t,at+n])?;
            for (role,name) in [("co","协调者"),("re","跨平台交付清单与完整性核对研究者"),("en","工程师"),("ve","验收复核员")] {
                db.execute("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES(?,?,?,?,?,?)",params![format!("{g}-{role}-1"),g,role,name,if n<active{"active"}else{"disabled"},at+n])?;
            }
            let member=format!("{g}-en-1");
            db.execute("INSERT INTO tasks(id,flow_id,goal_id,group_id,member_id,source,title,state,created_at,updated_at,origin,snapshot,cleaned,progress,provider,model) VALUES(?1,?1,'plan',?2,?3,'first',?4,?5,?6,?6,'group','{}',1,?7,'codex','gpt-6.3-astra')",params![t,g,member,label,if n<active{"running"}else{"done"},at+n,if n==0{"正在运行 cargo test"}else{"核对最新的交付记录"}])?;
            event(db,"group.created",&t,"co-1",json!({"group_id":g,"name":label}))?;
            if n>=active {
                for phase in ["group.delivered","group.retained","group.cleanup_started","group.released"]{
                    event(db,phase,&t,"host",json!({"group_id":g,"verified":true,"retention":[],"creator":"core","reason":"交付清单已留存"}))?;
                }
            } else {
                for (index,(sender,recipient,kind,text)) in [("co","en","delegate","请复核右侧摘要与列表层级。"),("en","co","result","**复查结果**\n\n三档窗口的标题间距一致。"),("ve","co","check","已复查窗口与卡片的尺寸。")].iter().enumerate() {
                    db.execute("INSERT INTO handoffs(id,task_id,goal_id,sender,recipient,text,created_at,kind,source_job) VALUES(?,?,'plan',?,?,?,?,?,?)",
                      params![format!("detail-{g}-{index}"),t,format!("{g}-{sender}-1"),format!("{g}-{recipient}-1"),text,at+index as i64,kind,t])?;
                }
                event(db,"receipt",&t,&member,json!({"item":{"type":"reasoning","summary":["先核对卡片边界，再逐一检查交付项。"]},"action_id":format!("think-{n}")}))?;
                event(db,"receipt",&t,&member,json!({"item":{"type":"commandExecution","command":if n==0{"cargo test"}else{"npm run check"},"status":"inProgress"},"action_id":format!("act-{n}")}))?;
            }
        }
        if crossing {
            db.execute("INSERT INTO group_messages(id,goal_id,task_id,from_group,to_group,member_id,kind,text,created_at) VALUES('across','plan','unit-job-0','unit-0','unit-4','unit-0-co-1','direct','请核实最小窗口的交付记录',?)",[at])?;
            event(db,"group.message","unit-job-0","unit-0-co-1",json!({"message_id":"across","from_group":"unit-0","to_group":"unit-4","kind":"direct"}))?;
        }
        if !rich {return Ok(())}
        for i in 0..3 {
            let (a,b)=if i==1 {("unit-1","unit-0")}else{("unit-0","unit-1")};
            let key=format!("exchange-{i}");
            let line=["已整理三种窗口下的截图。","请补充最小窗口的对照。","小窗口也已复核，交付清单已更新。"][i];
            let t=format!("unit-job-{}",i%2);
            db.execute("INSERT INTO group_messages(id,goal_id,task_id,from_group,to_group,member_id,kind,text,created_at) VALUES(?,'plan',?,?,?,?,'direct',?,?)",params![key,t,a,b,format!("{a}-co-1"),line,at+i as i64])?;
            event(db,"group.message",&t,&format!("{a}-co-1"),json!({"message_id":key,"from_group":a,"to_group":b,"kind":"direct"}))?;
        }
        for i in 1..=21 {
            let key=format!("post-{i}");
            db.execute("INSERT INTO board_posts(id,goal_id,group_id,member_id,task_id,type,text,groups,refs,root_post,source_id,created_at) VALUES(?1,'plan','unit-0','unit-0-co-1','unit-job-0','discovery',?2,'[\"unit-1\"]','[]',?1,?1,?3)",params![key,format!("第 {i} 份交付核对已登记。"),at+i])?;
            event(db,"board.posted","unit-job-0","unit-0-co-1",json!({"post_id":key,"type":"discovery"}))?;
        }
        for (client,model,member,input,cached,output) in [("codex","gpt-6.3-astra","co-1",101_000_000,98_800_000,218_000),("claude","claude-sonnet-4-6","ve-1",400_000,180_000,50_000)]{
            db.execute("INSERT INTO attempts(id,job_id,task_id,member_id,rev,created_at,ended_at,state,provider,model,effort,build,identity) VALUES(?1,?1,'turn-80',?2,1,?3,?3,'done',?1,?4,'high','isolation',?1)",params![client,member,at,model])?;
            event(db,"identity","turn-80",member,json!({"attempt_id":client,"identity":client,"limits":{"primary":{"rateLimitType":"seven_day","windowDurationMins":10080,"usedPercent":32,"resetsAt":now()+86400000}}}))?;
            event(db,"usage","turn-80",member,json!({"attempt_id":client,"usage":{"billing":"subscription","delta":{"inputTokens":input,"cachedInputTokens":cached,"outputTokens":output,"totalTokens":input+output+if client=="claude"{cached}else{0}}}}))?;
        }
        Ok(())
    })
}

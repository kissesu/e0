//! 仅供桌面离线截图。真实生成、复核并登记本地能力。已结束目标与群分布是明确标记的历史负载。
use super::*;
use anyhow::ensure;
use e0d::db::now;
#[path = "scratch.rs"]
mod scratch;

#[test]
#[ignore = "由观测窗口截图脚本创建专用的空白库"]
fn desktop_history_fixture() -> Result<()> {
    let store = scratch::fresh()?;
    let mut lab = Lab {
        _dir: tempfile::tempdir()?,
        store,
        goal: String::new(),
    };
    lab.goal = lab.create_goal()?;
    let revision = lab.register()?;
    let job = lab.next()?;
    let search = lab.call(&job, "e0_ability_search", json!({"query":"事件"}))?;
    let pick = lab.call(
        &job,
        "e0_ability_use",
        json!({"id":revision["id"],"args":["test.json"],
        "reason":"独立检查连续性","discovery":search["id"]}),
    )?;
    let work = environment::work(&lab.store.root, "core");
    fs::write(work.join("test.json"), "[]")?;
    let command = field(&pick, "command");
    let archive = lab.store.read(|db| {
        Ok(db.query_row(
            "SELECT a.path FROM artifacts a JOIN abilities b ON b.artifact=a.id WHERE b.id=?",
            [field(&revision, "id")],
            |row| row.get::<_, String>(0),
        )?)
    })?;
    let call = field(&pick, "call");
    ensure!(
        command
            == format!(
                "E0_ABILITY_CALL={call} node --preserve-symlinks-main '{archive}' 'test.json'"
            ),
        "意外的本机命令"
    );
    let output = Command::new("node")
        .env("E0_ABILITY_CALL", call)
        .arg("--preserve-symlinks-main")
        .arg(archive)
        .arg("test.json")
        .current_dir(&work)
        .output()?;
    ensure!(output.status.success(), "事件检查未成功");
    lab.emit(
        &job,
        json!({"type":"commandExecution","status":"completed","command":command,"exitCode":0,
        "cwd":work,"aggregatedOutput":String::from_utf8(output.stdout)?}),
    )?;
    lab.store.write(|db|{
        // 中止夹具中尚在模拟执行的工作，不让实际启动的应用领取它们。
        db.execute("UPDATE jobs SET state='stopped'",[])?;
        db.execute("UPDATE tasks SET state='stopped',cleaned=1",[])?;
        db.execute("UPDATE attempts SET state='stopped',ended_at=?",[now()])?;
        let groups=[("改进 e0",62),("校验目标",3),("桌面更新",1),("远程同步原型",196),("多语言界面",158),
          ("浏览器插件",142),("旧库迁移核对",96),("会话压缩阈值",71),("日志脱敏规则",63),
          ("依赖许可清点",58),("安装包体积排查",47),("工作树清理脚本",44),("提醒漏发排查",39),("周报自动汇总",25)];
        let at=now();
        let roles=["调研","实现","复核","整理","回归","打包"];
        for (i,(name,n)) in groups.iter().enumerate(){
            let goal=match i{0=>"e0-self".into(),1=>lab.goal.clone(),_=>format!("sample-{i:02}")};
            if i>1 {
                let state=if i==2{"active"}else{"terminated"};
                db.execute("INSERT INTO goals(id,name,state,goal,grant_json,origin_id,created_at,updated_at)
                    VALUES(?1,?2,?3,'隔离历史负载',(SELECT default_grant FROM settings),'',?4,?4)",
                    params![goal,name,state,at])?;
                event(db,"goal.created","","co-1",json!({"goal_id":goal,"name":name}))?;
            }
            for j in 0..*n {
                let id=format!("G-{i:02}-{j:03}");
                let title=format!("{}群 · 第 {} 组",roles[j%roles.len()],n-j);
                let live=i<3&&j<2;
                let state=if live{"active"}else{"released"};
                db.execute("INSERT INTO groups(id,name,goal_id,creator,status,temporary,mission,exit_when,workspace,created_at)
                    VALUES(?,?,?,'core',?,1,'隔离窗口负载','核对群记录','',?)",params![id,title,goal,state,at])?;
                event(db,"group.created","","co-1",json!({"group_id":id,"name":title,"goal_id":goal}))?;
                if live{
                    db.execute("INSERT INTO members(id,group_id,role,name,status,created_at) VALUES(?,?,'co','协调者','active',?)",
                        params![format!("{id}-co-1"),id,at])?;
                }else{
                    event(db,"group.released","","host",json!({"group_id":id,"goal_id":goal,"bytes":(40+(j*37)%380)*1048576,
                      "directories":[],"verified":true,"tracked_processes_remaining":0,"fixture":true}))?;
                }
            }
        }
        ensure!(db.query_row("SELECT count(*) FROM groups",[],|r|r.get::<_,usize>(0))?==1007,"群计数不符");
        Ok(())
    })
}

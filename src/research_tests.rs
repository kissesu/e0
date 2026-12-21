use super::*;
struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn call(app: &mut App, p: &str, cmd: &str, b: V) -> Result<V> {
    app.call(&json!({"cmd":cmd,"project":p,"request":id(),"body":b}))
}
fn setup() -> Result<(Temp, App, String)> {
    let dir = Temp(env::temp_dir().join(id()));
    fs::create_dir(&dir.0)?;
    let mut app = App::open(dir.0.clone())?;
    let p = call(&mut app, "global", "project", json!({"name":"研究"}))?["id"]
        .as_str()
        .unwrap()
        .to_owned();
    call(&mut app, &p, "bot", json!({"enabled":true}))?;
    Ok((dir, app, p))
}
fn count(app: &App, table: &str) -> i64 {
    app.db
        .query_row(&format!("select count(*) from {table}"), [], |r| r.get(0))
        .unwrap()
}
#[test]
fn existing_card_is_not_delivery() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "create", json!({"title":"缺口"}))?;
    call(&mut app, &p, "goal", json!({"text":"缺口"}))?;
    app.tick()?;
    assert_eq!(count(&app, "proposal"), 0);
    assert_eq!(count(&app, "research"), 1);
    Ok(())
}

use research::DAY;
fn advance(app: &mut App, at: i64) -> Result<()> {
    let tx = app.db.transaction()?;
    research::observe(&tx, at)?;
    tx.commit()?;
    Ok(())
}
fn idle(app: &mut App, at: i64) -> Result<()> {
    let before = app.db.total_changes();
    advance(app, at)?;
    assert_eq!(app.db.total_changes(), before);
    Ok(())
}
#[test]
fn comparison_restart_and_revoke() -> Result<()> {
    let (dir, mut app, p) = setup()?;
    let goal = call(
        &mut app,
        &p,
        "goal",
        json!({"text":"消除遮挡","layout":true}),
    )?;
    app.tick()?;
    let view = call(&mut app, &p, "read", json!({}))?;
    let proposal = &view["proposals"][0];
    assert!(proposal["reason"].as_str().unwrap().contains("放弃原线位"));
    assert_eq!(count(&app, "task"), 0);
    let raw: String = app
        .db
        .query_row("select controls from research", [], |r| r.get(0))?;
    let controls: V = serde_json::from_str(&raw)?;
    assert_eq!(controls["layout"]["overlap"], json!([true, false]));
    let at = now();
    idle(&mut app, at + DAY)?;
    drop(app);
    let mut app = App::open(dir.0.clone())?;
    advance(&mut app, at + 15 * DAY)?;
    idle(&mut app, at + 16 * DAY)?;
    assert_eq!(count(&app, "proposal"), 1);
    assert_eq!(count(&app, "usage"), 2);
    assert_eq!(count(&app, "research"), 2);
    call(&mut app, &p, "revokeGoal", json!({"id":goal["id"]}))?;
    assert!(call(&mut app, &p, "adopt", json!({"id":proposal["id"]})).is_err());
    idle(&mut app, at + 23 * DAY)?;
    assert_eq!(
        call(&mut app, &p, "read", json!({}))?["proposals"],
        json!([])
    );
    Ok(())
}
#[test]
fn six_causes_one_window() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    let g = call(&mut app, &p, "goal", json!({"text":"复查"}))?;
    call(&mut app, &p, "create", json!({"title":"复查"}))?;
    call(&mut app, &p, "remember", json!({"text":"颜色"}))?;
    for _ in 0..2 {
        call(&mut app, &p, "reviewGoal", json!({"id":g["id"]}))?;
    }
    let at = now() + 7 * DAY;
    advance(&mut app, at)?;
    assert_eq!(count(&app, "wake"), 6);
    assert_eq!(count(&app, "usage"), 1);
    assert_eq!(count(&app, "research"), 1);
    idle(&mut app, at)?;
    idle(&mut app, at + DAY)?;
    Ok(())
}
#[test]
fn paused_and_expired() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    let g = call(&mut app, &p, "goal", json!({"text":"暂停"}))?;
    let at = now();
    call(&mut app, &p, "bot", json!({"enabled":false}))?;
    idle(&mut app, at + DAY)?;
    assert!(call(&mut app, &p, "reviewGoal", json!({"id":g["id"]})).is_err());
    call(&mut app, &p, "bot", json!({"enabled":true}))?;
    advance(&mut app, at + DAY)?;
    call(&mut app, &p, "pause", json!({"enabled":true,"rev":1}))?;
    idle(&mut app, at + 8 * DAY)?;
    advance(&mut app, at + 30 * DAY)?;
    assert_eq!(count(&app, "schedule where state='expired'"), 1);
    idle(&mut app, at + 31 * DAY)?;
    assert_eq!(count(&app, "usage"), 1);
    Ok(())
}
#[test]
fn project_cost_and_unknown() -> Result<()> {
    for (cost, state) in [(Some(16), "budget"), (None, "unknown")] {
        let (_dir, mut app, p) = setup()?;
        call(&mut app, &p, "goal", json!({"text":"初次"}))?;
        app.tick()?;
        app.db.execute("update usage set cost=?", [cost])?;
        call(&mut app, &p, "goal", json!({"text":"其他"}))?;
        app.tick()?;
        assert_eq!(count(&app, &format!("schedule where state='{state}'")), 1);
        assert_eq!(count(&app, "usage"), 1);
        idle(&mut app, now() + DAY)?;
    }
    Ok(())
}
#[test]
fn cooldown_and_count_limit() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    let g = call(&mut app, &p, "goal", json!({"text":"次数"}))?;
    app.tick()?;
    let at = now();
    for i in 1..6 {
        call(&mut app, &p, "reviewGoal", json!({"id":g["id"]}))?;
        idle(&mut app, at + (i - 1) * 60_000 + 10)?;
        advance(&mut app, at + i * 60_000)?;
    }
    assert_eq!(count(&app, "usage"), 6);
    assert_eq!(
        count(&app, "schedule where state='finished' and spent=6"),
        1
    );
    assert!(call(&mut app, &p, "reviewGoal", json!({"id":g["id"]})).is_err());
    idle(&mut app, at + 7 * DAY)?;
    Ok(())
}
#[test]
fn near_due_change() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    let g = call(&mut app, &p, "goal", json!({"text":"边界"}))?;
    app.tick()?;
    let due: i64 = app
        .db
        .query_row("select due from schedule where state='pending'", [], |r| {
            r.get(0)
        })?;
    call(&mut app, &p, "reviewGoal", json!({"id":g["id"]}))?;
    advance(&mut app, due - 1)?;
    idle(&mut app, due)?;
    advance(&mut app, due + 60_000)?;
    assert_eq!(count(&app, "wake where trigger_id='到期复查'"), 1);
    Ok(())
}
#[test]
fn interrupted_settlement_is_atomic() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"原子提交"}))?;
    app.db.execute_batch("create temp trigger interrupted before insert on usage begin select raise(abort,'模拟中断'); end")?;
    assert!(app.tick().is_err());
    for table in ["schedule", "wake", "research", "usage", "proposal"] {
        assert_eq!(count(&app, table), 0);
    }
    app.db.execute_batch("drop trigger interrupted")?;
    app.tick()?;
    assert_eq!(count(&app, "usage"), 1);
    assert_eq!(count(&app, "proposal"), 1);
    Ok(())
}

#[test]
fn opposite_sample_and_unrelated_events() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"对照","layout":true}))?;
    app.db.execute(
        "update project_goal set fixture=json_set(fixture,'$.card[3]',100)",
        [],
    )?;
    app.tick()?;
    let view = call(&mut app, &p, "read", json!({}))?;
    assert!(
        view["proposals"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("暂缓调整")
    );
    call(&mut app, &p, "create", json!({"title":"其他"}))?;
    idle(&mut app, now() + DAY)?;
    call(&mut app, &p, "remember", json!({"text":"习惯"}))?;
    advance(&mut app, now() + 2 * DAY)?;
    assert_eq!(count(&app, "wake where trigger_id='知识变化'"), 1);
    assert_eq!(count(&app, "proposal"), 1);
    Ok(())
}

#[test]
fn task_event_and_goal_expiry() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"任务变化"}))?;
    app.tick()?;
    let proposal = call(&mut app, &p, "read", json!({}))?["proposals"][0]["id"].clone();
    let task = call(&mut app, &p, "adopt", json!({"id":proposal}))?;
    let at = now();
    advance(&mut app, at + DAY)?;
    assert_eq!(count(&app, "wake where trigger_id='任务事件'"), 1);
    let view = call(&mut app, &p, "read", json!({}))?;
    assert!(
        view["feed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|x| x["target"] == task["id"] && x["type"] == "research")
    );
    app.db
        .execute("update goal set expires_at=?", [at + 7 * DAY])?;
    advance(&mut app, at + 7 * DAY)?;
    assert_eq!(count(&app, "usage"), 2);
    assert_eq!(count(&app, "schedule where state='expired'"), 1);
    Ok(())
}

#[test]
fn missing_receipt_blocks_another_charge() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"账目"}))?;
    app.tick()?;
    app.db.execute("delete from usage", [])?;
    advance(&mut app, now() + 7 * DAY)?;
    assert_eq!(count(&app, "schedule where state='unknown'"), 1);
    assert_eq!(count(&app, "research"), 1);
    idle(&mut app, now() + 8 * DAY)?;
    Ok(())
}

#[test]
fn second_match_renamed() -> Result<()> {
    let (_dir, mut app, p) = setup()?;
    call(&mut app, &p, "create", json!({"title":"重复"}))?;
    let second = call(&mut app, &p, "create", json!({"title":"重复"}))?;
    call(&mut app, &p, "goal", json!({"text":"重复"}))?;
    app.tick()?;
    assert_eq!(count(&app, "research where verdict like '%多张卡%'"), 1);
    call(
        &mut app,
        &p,
        "edit",
        json!({"id":second["id"],"rev":1,"title":"其他"}),
    )?;
    let at = now() + DAY;
    advance(&mut app, at)?;
    assert_eq!(count(&app, "research where verdict like '%原卡未交付%'"), 1);
    assert_eq!(count(&app, "proposal"), 0);
    idle(&mut app, at + DAY)?;
    Ok(())
}

#[test]
fn detached_charge_after_restart() -> Result<()> {
    let (dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"错账"}))?;
    app.tick()?;
    app.db
        .execute("update usage set plan_id=null,window_id=null", [])?;
    drop(app);
    let mut app = App::open(dir.0.clone())?;
    let at = now() + 7 * DAY;
    advance(&mut app, at)?;
    assert_eq!(count(&app, "schedule where state='unknown'"), 1);
    assert_eq!(count(&app, "usage"), 1);
    idle(&mut app, at + DAY)?;
    Ok(())
}

#[test]
fn project_budget_is_scoped_after_restart() -> Result<()> {
    let (dir, mut app, p) = setup()?;
    call(&mut app, &p, "goal", json!({"text":"预算"}))?;
    app.tick()?;
    app.db.execute("update usage set cost=16", [])?;
    drop(app);
    let mut app = App::open(dir.0.clone())?;
    let other = call(&mut app, "global", "project", json!({"name":"研究"}))?;
    let q = other["id"].as_str().unwrap();
    call(&mut app, q, "bot", json!({"enabled":true}))?;
    call(&mut app, q, "goal", json!({"text":"预算"}))?;
    let at = now() + 7 * DAY;
    advance(&mut app, at)?;
    advance(&mut app, at)?;
    assert_eq!(count(&app, "schedule where state='budget'"), 1);
    for (project, expected) in [(p.as_str(), 16), (q, 1)] {
        let spent: i64 = app.db.query_row(
            "select sum(cost) from usage where project_id=?",
            [project],
            |r| r.get(0),
        )?;
        assert_eq!(spent, expected);
    }
    idle(&mut app, at + DAY)?;
    Ok(())
}

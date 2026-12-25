use super::*;
use workspace::managed::Stopped;
use workspace::{Uncertain, git};

pub const RULE: &str = "执行器在独占工作树内完成任务，只禁止改动 macOS 系统级文件和配置，其余操作不逐项询问。e0 归集候选，执行器不合入。独立复核和文本检查都通过后自动快进 main、登记交付并回收工作树";
// 以往版本的内置规则。打开旧实例时换成现行规则。
pub const PRIOR: [&str; 3] = [
    "执行器在独占工作树内完成任务，只禁止改动 macOS 系统级文件和配置，其余操作不逐项询问。e0 归集候选，执行器不合入。独立复核和文本测试通过后，仅本人另行批准可快进 main，签收后检查回收",
    "仅在独占临时工作树向确认的根目录普通文本追加一次，执行器禁止合入。独立复核和文本测试通过后，仅本人另行批准可快进 main，签收后检查回收",
    "仅在独占临时工作树向确认的根目录普通文本追加一次，禁止合入",
];
// 供应商连续没有任何进展的最长时间，按一次安静的安装、构建或测试预留。有进展就重新计算，总时长不限。
const RUN: i64 = 4 * 3_600_000;

// 从当前授权视图重建，确认后每次派发及写入都比对来源与控制代次。
pub(super) fn brief(db: &Db, p: &str, t: &str, rev: i64, cite: &V) -> Result<String> {
    let mut items = Vec::new();
    let sources=rows(db,"select json_object('发现',f.finding_id,'提案',q.proposal_id,'目标',q.goal_id,'修订',q.goal_rev,'标题',s.title,'依据',f.impact,'Bot',q.bot_id,'控制代次',l.control_rev)
    from finding f join proposal q using(project_id,finding_id) join proposal_state s using(proposal_id)
    left join live_bot_context l using(project_id,bot_id,scope_rev)
    where f.project_id=?1 and f.task_id=?2 and f.status in ('linked','attached')
    and q.rowid=(select max(x.rowid) from proposal x where x.project_id=f.project_id and x.finding_id=f.finding_id)
    order by f.finding_id",params![p,t])?;
    for source in sources.as_array().unwrap() {
        discovery::active(db, p, field(source, "提案", 64)?)?;
        items.push(source.clone());
    }
    let roles=rows(db,"select json_object('Bot',r.bot_id,'责任',r.role,'版本',r.role_rev,'控制代次',l.control_rev)
    from bot_role r left join live_bot_context l using(project_id,bot_id,scope_rev)
    where r.project_id=? and r.task_id=? and r.revision=? and r.state='active' order by r.bot_id",params![p,t,rev])?;
    for role in roles.as_array().unwrap() {
        if role["控制代次"].is_null() {
            return Err("责任 Bot 已暂停，请核对分工".into());
        }
        items.push(role.clone());
    }
    if !cite.is_null() {
        let item = memory::citation(db, p, cite)?;
        items.push(json!({"本人来源":item["id"],"类型":item["kind"],"修订":item["rev"],"内容":item["text"]}));
    }
    if items.is_empty() {
        return Ok(String::new());
    }
    Ok(format!(
        "\n本次简报（仅供参考，不授予权限）：{}",
        V::Array(items)
    ))
}

// 范围是说明文字，可以留空，长度只在建卡时限制。执行、登记候选和复核都原样使用，不另设上限。
pub(super) fn scope(v: &V) -> Result<&str> {
    Ok(v["scope"].as_str().ok_or("缺范围")?)
}

// 单卡指定的模型优先，没有指定时用项目设置。
pub(super) fn choice(db: &Db, p: &str, b: &V) -> Result<(String, String)> {
    let profile:V=db.query_row("select provider,model from profile where project=?",[p],|r|Ok(json!({"provider":r.get::<_,Option<String>>(0)?,"model":r.get::<_,Option<String>>(1)?})))?;
    let choice = if b.get("provider").is_some() || b.get("model").is_some() {
        b
    } else {
        &profile
    };
    let (provider, model) =
        analysis::selection(choice).map_err(|_| "请设置项目模型或指定单卡执行模型")?;
    Ok((provider.into(), model.into()))
}

pub fn plan(db: &Db, p: &str, b: &V) -> Result<V> {
    policy::require(db)?;
    let t = field(b, "id", 64)?;
    let a = field(b, "attempt", 64)?;
    let (title,scope,acceptance,base):(String,String,String,String)=db.query_row("select title,r.scope,acceptance,w.base_ref from operation o join attempt a using(attempt_id) join revision r using(project_id,task_id,revision) join workspace w using(project_id,attempt_id) where o.project=? and o.task=? and o.attempt_id=? and a.revision=? and o.stage='workspace' and w.state='active'",params![p,t,a,b["rev"].as_i64()],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?)))?;
    let (provider, model) = choice(db, p, b)?;
    let shown = if scope.is_empty() {
        "未填写，按任务说明判断"
    } else {
        &scope
    };
    let mut prompt = format!("任务：{title}\n范围：{shown}\n验收：{acceptance}");
    if handed(db, a)?.is_some() {
        prompt.push_str("\n上次执行中断，工作树保留了当时的改动。先核对现状，再继续完成。");
    }
    prompt.push_str(&brief(
        db,
        p,
        t,
        b["rev"].as_i64().ok_or("缺修订")?,
        &b["citation"],
    )?);
    if let Some(text) = discussion::source(db, p, t, &scope)? {
        prompt.push_str("\n完整讨论：\n");
        prompt.push_str(&text);
    }
    if b.get("supplement").is_some() {
        prompt.push_str("\n补充要求：");
        prompt.push_str(field(b, "supplement", 4800)?);
    }
    if prompt.len() > session::LIMIT {
        return Err("正文过长，请缩短任务说明或补充要求".into());
    }
    Ok(
        json!({"id":t,"rev":b["rev"],"provider":provider,"model":model,"prompt":prompt,"scope":scope,"base":base}),
    )
}

struct Last {
    provider: String,
    model: String,
    thread: Option<String>,
    // 最近一次有接收回执的回合。最后一轮没有等到回执时，这里是更早的一轮。
    turn: Option<String>,
    lost: bool,
}
// 最近一次交给供应商的回合。已接收，或已发往某个会话却没有等到回执，工作树都可能留有改动。
// 其他流的分片不是 JSON，先按流筛选再取字段。
fn handed(db: &Db, attempt: &str) -> Result<Option<Last>> {
    Ok(db
        .query_row(
            "with sent as (select b.provider,b.requested,c.rowid n,json_extract(c.content_ref,'$.kind') kind,
              json_extract(c.content_ref,'$.thread') thread,json_extract(c.content_ref,'$.turn') turn
             from session s join model b using(binding_id) join turn t using(session_id) join chunk c using(turn_id)
             where s.attempt_id=? and case when c.stream_id='facts' then json_extract(c.content_ref,'$.kind')='accepted'
              or json_extract(c.content_ref,'$.kind')='unknown' and json_extract(c.content_ref,'$.thread') is not null end)
             select provider,requested,thread,
              (select x.turn from sent x where x.kind='accepted' and x.thread is sent.thread order by x.n desc limit 1),
              kind='unknown' from sent order by n desc limit 1",
            [attempt],
            |r| {
                Ok(Last {
                    provider: r.get(0)?,
                    model: r.get(1)?,
                    thread: r.get(2)?,
                    turn: r.get(3)?,
                    lost: r.get(4)?,
                })
            },
        )
        .optional()?)
}
// 延长仍有效的租约和预留，返回新的到期时间。
fn extend(db: &Db, j: &Job) -> Result<i64> {
    let until = now() + RUN;
    let lease = db.execute(
        "update lease set expires_at=max(expires_at,?1) where attempt_id=?2 and project_id=?3 and revoked_at is null",
        params![until, j.a, j.p],
    )?;
    let reservation = db.execute(
        "update reservation set expires_at=max(expires_at,?1) where attempt_id=?2 and project_id=?3",
        params![until, j.a, j.p],
    )?;
    if (lease, reservation) != (1, 1) {
        return Err("租约或预留已失效，可取消后重开".into());
    }
    Ok(until)
}
// 本人这次启动执行，把未撤销的租约和预留续到当前控制代次。
fn renew(db: &Db, j: &Job) -> Result<()> {
    extend(db, j)?;
    db.execute(
        "update attempt set control_rev=? where attempt_id=? and state='running'",
        params![control(db, &j.p)?.0, j.a],
    )?;
    Ok(())
}

pub fn start(db: &Db, root: &Path, p: &str, b: &V, receipt: &str, request: &str) -> Result<V> {
    let plan = plan(db, p, b)?;
    let mut j = jobs(db)?
        .into_iter()
        .find(|j| j.p == p && j.a == b["attempt"])
        .ok_or("缺普通任务")?;
    if !idle(db, &j)? {
        return Err("已有写者，请等待结束后重试".into());
    }
    // 系统保护不可用时留在原处，修复后重新执行。没有放行入口。
    guard::ready(&[&root.join(&j.a).join("worker")])?;
    renew(db, &j)?;
    let turn = session::open(
        db,
        root,
        (p, &j.t, b["rev"].as_i64().ok_or("缺修订")?),
        &j.a,
        (field(&plan, "provider", 20)?, field(&plan, "model", 120)?),
        plan["prompt"].as_str().ok_or("缺正文")?,
        (receipt, request),
    )?;
    let key = turn.session.as_str();
    settings::capture_bots(db, p, &turn.message)?;
    db.execute(
        "update attempt set binding_id=? where attempt_id=?",
        params![key, j.a],
    )?;
    memory::record_use(db, p, key, &b["citation"], receipt, true)?;
    let context = live_context(db, &j, key)?;
    db.execute(
        "update operation set result=? where attempt_id=?",
        params![
            hash(
                json!([
                    key,
                    plan["provider"],
                    plan["model"],
                    plan["scope"],
                    turn.intent,
                    context
                ])
                .to_string()
            ),
            j.a
        ],
    )?;
    next(db, &j, "executing", "执行已提交，等待派发")?;
    j.stage = "executing".into();
    j.base = field(&plan, "base", 64)?.to_owned();
    if !permits_effect(db, &j)? {
        return Err("策略、写者、控制代次或租约失效，可取消后重开".into());
    }
    Ok(json!({"session":turn.session,"message":turn.message}))
}

pub(super) fn binding(db: &Db, j: &Job) -> Result<V> {
    Ok(db.query_row("select s.session_id,b.provider,b.requested,r.scope,i.intent_id,t.turn_id,l.expires_at,a.control_rev,o.result,t.state,b.actual
 from attempt a join operation o using(attempt_id) join model b using(binding_id)
 join session s using(project_id,attempt_id,binding_id) join turn t using(project_id,session_id)
 join intent i on i.target=t.turn_id join revision r using(project_id,task_id,revision)
 join lease l using(project_id,attempt_id,writer_epoch) join reservation v using(project_id,attempt_id)
 where a.attempt_id=? and b.role='executor' and s.session_id=b.binding_id and s.recipient=b.provider
 and s.controller='managed:'||a.task_id||':'||a.revision and t.ordinal=1 and i.action in ('handoff','sendManaged')
 and v.expires_at>? and not exists(select 1 from policy where policy_id='ordinary' and revision<>1) and exists(select 1 from policy where policy_id='ordinary' and revision=1 and enabled=1 and source='built-in' and protected_scope='临时文本' and integrity=?)",
 params![j.a,now(),hash(RULE)],|r|Ok(json!({"session":r.get::<_,String>(0)?,"provider":r.get::<_,String>(1)?,"model":r.get::<_,String>(2)?,"scope":r.get::<_,String>(3)?,"intent":r.get::<_,String>(4)?,"message":r.get::<_,String>(5)?,"expires":r.get::<_,i64>(6)?,"control":r.get::<_,i64>(7)?,"digest":r.get::<_,String>(8)?,"state":r.get::<_,String>(9)?,"actual":r.get::<_,Option<String>>(10)?})))?)
}
pub(super) fn live_context(db: &Db, j: &Job, key: &str) -> Result<V> {
    let (rev,grant): (i64,i64) = db.query_row(
        "select revision,rev from attempt join readable_project using(project_id) where attempt_id=? and project_id=? and task_id=?",
        params![j.a, j.p, j.t],
        |r| Ok((r.get(0)?,r.get(1)?)),
    )?;
    let cite=db.query_row("select u.source_id,s.kind,u.policy_rev,g.nonce from memory_use u join memory_source s using(scope,source_id,source_rev) join readable_project g on g.project_id=u.project_id where u.project_id=? and u.brief_id=? and u.purpose='execution'",params![j.p,key],|r|Ok(json!({"id":r.get::<_,String>(0)?,"kind":r.get::<_,String>(1)?,"policy":r.get::<_,i64>(2)?,"access":hash(r.get::<_,String>(3)?),"rev":1}))).optional()?.unwrap_or(V::Null);
    Ok(json!([brief(db, &j.p, &j.t, rev, &cite)?, cite, grant]))
}

pub(super) fn authorized(db: &Db, j: &Job) -> Result<bool> {
    let Ok(v) = binding(db, j) else {
        return Ok(false);
    };
    let Ok(context) = live_context(db, j, field(&v, "session", 64)?) else {
        return Ok(false);
    };
    Ok(v["digest"]
        == hash(
            json!([
                v["session"],
                v["provider"],
                v["model"],
                v["scope"],
                v["intent"],
                context
            ])
            .to_string(),
        ))
}

pub(super) fn run(root: &Path, j: &Job) -> Result<V> {
    let db = Db::open_with_flags(
        root.join("business.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    storage::configure(&db)?;
    // 主线程持有写锁时可能正在运行 Git 核对候选。执行线程多等一会，不因此中断整个回合。
    db.busy_timeout(Duration::from_secs(30))?;
    db.execute_batch(include_str!("../../schema/delivery.sql"))?;
    let v = binding(&db, j)?;
    let owned = root.join(&j.a);
    let worker = owned.join("worker");
    let repo = &j.repository;
    // 本人停止不等于归属不明。只在没有执行进程时直接返回，执行期间由回合先确认进程全部退出。
    // Git 无法确认退出、写者不符等仍按原样上报并隔离。
    let active = || j.ensure_active().map_err(|e| Stopped(e.to_string()));
    let check = |db: &Db| -> Result<()> {
        active()?;
        if workspace::free(root)? < FLOOR + COST {
            return Err(workspace::SPACE.into());
        }
        if !permits_effect(db, j)? || binding(db, j)?["digest"] != v["digest"] {
            // 停止标志先于控制记录生效。上面核对之后才停止的，在这里认出，不当成授权失效。
            active()?;
            return Err("授权失效".into());
        }
        if workspace::creation_for(&owned, &["", "owner", "worker", "worker/.git"])? != j.creation
            || fs::read_to_string(owned.join("owner"))? != j.a
        {
            return Err("授权失效".into());
        }
        Ok(())
    };
    let verify = || -> Result<()> {
        check(&db)?;
        workspace::repository::source(root, repo)?;
        if git(&worker, &["rev-parse", "--git-common-dir"])?
            != format!("{}/.git", field(repo, "path", 1024)?)
        {
            return Err("工作树不属于绑定的仓库".into());
        }
        check(&db)
    };
    verify()?;
    // 续接时保留上次的改动和提交，首次执行必须从干净基线开始。
    let provider = field(&v, "provider", 20)?;
    let model = field(&v, "model", 120)?;
    let last = handed(&db, &j.a)?;
    if last.is_some() {
        git(&worker, &["merge-base", "--is-ancestor", &j.base, "HEAD"])?;
    } else if git(&worker, &["rev-parse", "HEAD"])? != j.base {
        return Err("基线变化".into());
    } else {
        workspace::repository::Quiet::new(&worker)?.clean()?;
    }
    // 换了供应商或模型时从新会话开始，工作树保持不变。
    let last = last.filter(|v| v.provider == provider && v.model == model);
    let turn = ManagedTurn {
        root,
        resume: last.as_ref().and_then(|v| v.thread.as_deref()),
        prior: provider::Prior {
            turn: last.as_ref().and_then(|v| v.turn.as_deref()),
            lost: last.as_ref().is_some_and(|v| v.lost),
        },
        project: &j.p,
        session: field(&v, "session", 64)?,
        message: field(&v, "message", 64)?,
        revision: 1,
        intent: field(&v, "intent", 64)?,
        provider,
        model,
        attempt: &j.a,
        writer: &j.writer,
        control: v["control"].as_i64().ok_or("缺控制代次")?,
        expires: v["expires"].as_i64().ok_or("缺租约")?.into(),
        extend: &|db| extend(db, j),
        authorize: &|db, _| check(db),
    };
    turn.run(&db)?;
    verify()?;
    let writer = || workspace::managed::verify_writer(&owned, &j.a, &j.writer);
    writer()?;
    let head = collect(j, &worker, &verify)?;
    writer()?;
    Ok(json!({"head":head,"writer":j.writer}))
}
// 执行进程已全部退出，从工作树归集一份以原基线为父提交的候选。来源仓库的分支和文件都不改动。
pub(super) fn collect(j: &Job, worker: &Path, verify: &dyn Fn() -> Result<()>) -> Result<String> {
    let current = git(worker, &["rev-parse", "HEAD"])?;
    git(worker, &["merge-base", "--is-ancestor", &j.base, &current])?;
    // 执行期间仓库配置可能改变，归集前重读。含有 e0 无法停用的程序时不归集，还原后可继续。
    let quiet = workspace::repository::Quiet::new(worker).map_err(|e| {
        if e.is::<Uncertain>() {
            e
        } else {
            Stopped(e.to_string()).into()
        }
    })?;
    // 从这里起每条命令都停用过滤程序。write-tree 会重写索引，也可能重新读取文件内容并经过过滤程序。
    quiet.run(&["add", "-A"])?;
    verify()?;
    let tree = quiet.run(&["write-tree"])?;
    // 只看相对基线的改动。仓库里原有的链接和子模块没有变化时不影响归集。
    let changes = quiet.run(&["diff-tree", "-r", "-z", "--no-renames", &j.base, &tree])?;
    let mut changes = changes.split_terminator('\0');
    while let (Some(info), Some(name)) = (changes.next(), changes.next()) {
        let mode = info.split(' ').nth(1).unwrap_or_default();
        if !matches!(mode, "100644" | "100755" | "000000") {
            return Err(Stopped(format!("候选含链接或子仓库，暂不能归集 · {name}")).into());
        }
    }
    if tree == quiet.run(&["rev-parse", &format!("{}^{{tree}}", j.base)])? {
        return Err(Stopped("回合已结束，工作树没有可提交的改动".into()).into());
    }
    let head = quiet.run(&["commit-tree", &tree, "-p", &j.base, "-m", "受管候选"])?;
    verify()?;
    // 只移动本次工作树的分离 HEAD，保留候选可达性。
    quiet.run(&["update-ref", "--no-deref", "HEAD", &head, &current])?;
    quiet.settled()?;
    Ok(head)
}
// 供应商报告过实际模型，且就是请求的那一个。
pub(super) fn reported(v: &V) -> bool {
    let name = |key: &str| v[key].as_str().unwrap_or_default();
    provider::same_model(name("model"), name("actual"))
}
pub(super) fn complete(db: &Db, j: &Job, r: &V) -> Result<()> {
    let v = binding(db, j)?;
    if v["state"]!="completed" || !reported(&v) || !db.prepare("select 1 from chunk where turn_id=? and json_extract(content_ref,'$.kind')='final' and json_extract(content_ref,'$.writer')=?")?.exists(params![field(&v,"message",64)?,field(r,"writer",64)?])?{return isolate(db,j,"缺本轮终稿与实报模型")}
    let c = id();
    db.execute(
        "insert into candidate values(?1,?2,?3,1,?4,?5,'ordinary',1,?6,0)",
        params![c, j.p, j.a, j.base, field(r, "head", 64)?, scope(&v)?],
    )?;
    db.execute(
        "update operation set candidate=? where attempt_id=?",
        params![c, j.a],
    )?;
    next(
        db,
        j,
        "candidate",
        &format!(
            "{} / {} 已生成候选 {}，等待独立复核",
            field(&v, "provider", 20)?,
            field(&v, "actual", 120)?,
            field(r, "head", 64)?
        ),
    )
}

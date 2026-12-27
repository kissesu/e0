//! 配置文件是可编辑的人类规范。修订记录与任务快照只在宿主内流转。
use super::*;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use tempfile::NamedTempFile;

const MAX_BYTES: u64 = 64 * 1024;
const SECTIONS: [&str; 4] = ["## 角色", "## 能力", "## 职责", "## 规范"];

fn default_text(db: &Connection, group: &str, member: &str) -> Result<String> {
    let (name, role, checks) = if member.is_empty() {
        (
            db.query_row("SELECT name FROM groups WHERE id=?", [group], |r| {
                r.get::<_, String>(0)
            })?,
            String::new(),
            String::new(),
        )
    } else {
        db.query_row(
            "SELECT name,role,checks FROM members WHERE id=? AND group_id=?",
            params![member, group],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?
    };
    let (identity, duties, rules) = match role.as_str() {
        "" if group == CORE => (
            "核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群。".to_owned(),
            "接收人类的想法、问题和工作，保留原话、材料和出处。按实际需要组织协作，交付可复核的结果。",
            "人类可以随时加入。按原始要求和已有授权推进，只有改变目标或扩大授权时才等待人类决定。及时指出未知、纠正误判，在原条件下复测。",
        ),
        "" => (
            {
                let mission: String =
                    db.query_row("SELECT mission FROM groups WHERE id=?", [group], |r| {
                        r.get(0)
                    })?;
                let brief = mission.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("{name}是项目内的协作群。使命是{brief}")
            },
            "围绕群的使命与其他团队交换证据和结果。",
            "在项目授权内工作，通过核心群联系需要人类决定的事项。",
        ),
        "co" if group != CORE => (
            "我是项目群协调者，负责接手和分配本群的工作。".into(),
            "根据任务、成果要求与实际证据组织成员，沿委派编号回传进展、阻塞和结果。",
            "核对项目目标与本群工作范围。需要人类决定的事项由核心群办理。",
        ),
        "co" => (
            "我是协调者，负责接收本群的工作。".into(),
            "区分人类原话、已知事实、假设和待确认的问题。主动发现需求，按需制定计划、分工和调整团队。",
            "简单问题直接回答。委派后由接手成员直接答复，跟进结果与未决事项。以交接和执行记录核对进展。",
        ),
        "re" => (
            "我是研究者，负责调查问题。".into(),
            "提出能相互区分的解释，主动寻找反例，追溯证据来源。",
            "交付结论时写明适用条件和证据缺口，遇到反例时重新判断。",
        ),
        "en" => (
            "我是工程师，负责实现方案。".into(),
            "实现、运行并验证候选成果，保留输入、差异和复现条件。",
            "对照原要求检查结果。修复已发现的问题，重验原失败条件与相关行为。",
        ),
        "ve" => (
            "我是验证者，独立复核提交的成果。".into(),
            "针对同一份候选独立复现，记录方法、预期、实测、范围与缺口。",
            "只在本人草稿区重跑。区分支持、矛盾和未知，保留反例并交回原成员。",
        ),
        "ch" => (
            format!("我是检查者，跟进 {checks} 的工作。"),
            "检查计划、草案、依据和完成声明是否符合原始需求，及时指出疑点与理由。",
            "只读共享成果，在本人草稿区核对。把建议直接交还跟进对象，没有单方面否决权。",
        ),
        _ => bail!("未知的成员角色"),
    };
    let abilities = catalog::capabilities(db, group, &role)?;
    Ok(format!(
        "# {name}\n\n## 角色\n\n{identity}\n\n## 能力\n\n{abilities}\n\n## 职责\n\n{duties}\n\n## 规范\n\n{rules}\n"
    ))
}

fn path(root: &Path, group: &str, member: &str) -> Result<PathBuf> {
    let component = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
    };
    ensure!(
        component(group) && (member.is_empty() || component(member)),
        "配置对象不正确"
    );
    let mut p = root.to_owned();
    let parts: &[&str] = if member.is_empty() {
        &["groups", group]
    } else {
        &["groups", group, "members", member]
    };
    for part in parts {
        p.push(part);
        if !p.try_exists()? {
            fs::DirBuilder::new().mode(0o700).create(&p)?;
        }
        ensure!(p.symlink_metadata()?.is_dir(), "配置目录须为普通目录");
    }
    Ok(p.join(if member.is_empty() {
        "GROUP.md"
    } else {
        "AGENT.md"
    }))
}

fn read_file(p: &Path) -> Result<Option<String>> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(p)
    {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).context("无法读取配置文件，已保留原件"),
    };
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.nlink() == 1,
        "配置须为独立的普通文件"
    );
    let mut text = String::new();
    file.take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .context("配置须为 UTF-8 文本，已保留原件")?;
    ensure!(text.len() as u64 <= MAX_BYTES, "配置不能超过 64 KiB");
    ensure!(
        redact(&text) == text,
        "配置含有需要保护的内容，请先在本机编辑器中移除"
    );
    Ok(Some(text))
}

fn verify(text: &str) -> Result<()> {
    ensure!(
        !text.trim().is_empty() && !text.contains('\0'),
        "配置不能为空"
    );
    ensure!(text.len() as u64 <= MAX_BYTES, "配置不能超过 64 KiB");
    ensure!(redact(text) == text, "请勿在配置中写入秘密");
    let headings: Vec<_> = text
        .lines()
        .map(str::trim)
        .filter(|s| SECTIONS.contains(s))
        .collect();
    ensure!(headings == SECTIONS, "请依次保留角色、能力、职责和规范四段");
    Ok(())
}

fn remember(db: &Connection, text: &str) -> Result<String> {
    let rev = hash(text);
    db.execute(
        "INSERT OR IGNORE INTO config_revisions(rev,text,created_at) VALUES(?,?,?)",
        params![rev, text, now()],
    )?;
    Ok(rev)
}

pub(super) fn ensure_default(
    db: &Connection,
    root: &Path,
    group: &str,
    member: &str,
) -> Result<()> {
    let p = path(root, group, member)?;
    if p.symlink_metadata().is_ok() {
        if group == CORE
            && let Ok(Some(text)) = read_file(&p)
            && verify(&text).is_ok()
        {
            refresh_abilities(db, root, member, &text)?;
        }
        return Ok(());
    }
    let text = default_text(db, group, member)?;
    let mut file = NamedTempFile::new_in(p.parent().context("缺少配置目录")?)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(&p)?;
    Ok(())
}

fn signed(db: &Connection, group: &str, member: &str) -> Result<Option<String>> {
    Ok(db.query_row("SELECT json_extract(data,'$.rev') FROM events
        WHERE group_id=? AND kind='config.saved' AND json_extract(data,'$.member_id')=? ORDER BY seq DESC LIMIT 1",
        params![group,member], |r|r.get(0)).optional()?)
}

pub(super) fn establish(
    db: &Connection,
    root: &Path,
    a: &Actor,
    group: &str,
    member: &str,
) -> Result<()> {
    ensure_default(db, root, group, member)?;
    if group != CORE {
        let text = read_file(&path(root, group, member)?)?.context("新增配置缺失")?;
        ensure!(
            text == default_text(db, group, member)?,
            "新配置与群定义不一致"
        );
        let rev = remember(db, &text)?;
        a.record(
            db,
            "config.saved",
            json!({"group_id":group,"member_id":member,"rev":rev,"by":a.member,"generated":true}),
        )?;
    }
    Ok(())
}

// 更新能力时只动旧版自动生成的行。人工修改、其他三段和已冻结的任务均保留原文。
fn refresh_abilities(db: &Connection, root: &Path, member: &str, text: &str) -> Result<()> {
    const RETIRED: [&str; 5] = [
        "- 为目标范围内的新发现另开可独立推进的下游任务。说明期望结果与理由。",
        "- 提交完成声明和可核对依据，自动送交检查。文件成果同时提供相对路径与名称。",
        "- 指出影响当前结论的反例，请原成员按证据继续处理。",
        "- 按当前被复核的候选提交独立复测记录，标明支持、矛盾或未知。",
        "- 把本项工作交给本群研究者或工程师。说明预期结果与依据。由接手者直接答复，你无需复述。",
    ];
    let section = |heading: &str| {
        text.split_inclusive('\n')
            .take_while(|line| line.trim() != heading)
            .map(str::len)
            .sum::<usize>()
    };
    let start = section("## 能力");
    let end = section("## 职责");
    let lines = &text[start..end];
    let role: String = if member.is_empty() {
        String::new()
    } else {
        db.query_row("SELECT role FROM members WHERE id=?", [member], |r| {
            r.get(0)
        })?
    };
    let generated = catalog::capabilities(db, CORE, &role)?;
    if !lines.lines().any(|line| RETIRED.contains(&line.trim()))
        && generated
            .lines()
            .all(|line| lines.lines().any(|old| old.trim() == line))
    {
        return Ok(());
    }
    let mut updated = text[..start].to_owned();
    let mut inserted = false;
    for line in lines.split_inclusive('\n') {
        if RETIRED.contains(&line.trim()) || generated.lines().any(|current| current == line.trim())
        {
            if !inserted {
                updated.push_str(&generated);
                updated.push('\n');
                inserted = true;
            }
        } else {
            updated.push_str(line);
        }
    }
    updated.push_str(&text[end..]);
    if verify(&updated).is_ok() {
        persist_config(db, root, member, &hash(text), &updated, "host", "")?;
    }
    Ok(())
}

fn core_member(db: &Connection, member: &str) -> Result<()> {
    ensure!(
        member.is_empty()
            || db.query_row(
                "SELECT EXISTS(SELECT 1 FROM members WHERE id=? AND group_id='core')",
                [member],
                |r| r.get::<_, bool>(0)
            )?,
        "找不到核心群成员"
    );
    Ok(())
}

pub fn read_config(db: &Connection, root: &Path, member: &str) -> Result<Value> {
    core_member(db, member)?;
    read(db, root, CORE, member)
}

fn read(db: &Connection, root: &Path, group: &str, member: &str) -> Result<Value> {
    let default = default_text(db, group, member)?;
    let file = path(root, group, member)?;
    let (text, error) = match read_file(&file) {
        Ok(Some(t)) => {
            let issue = verify(&t).err().map(|e| e.to_string());
            (t, issue)
        }
        Ok(None) => (String::new(), Some("配置文件缺失，可恢复默认内容".into())),
        Err(e) => {
            return Ok(
                json!({"member_id":member,"text":"","rev":"","default_text":default,"error":e.to_string()}),
            );
        }
    };
    let rev = remember(db, &text)?;
    let mut data = json!({"member_id":member,"text":text,"rev":rev,"default_text":default});
    if group != CORE
        && let Some(active) = signed(db, group, member)?
        && active != rev
    {
        data["signed_rev"] = active.into();
        data["error"] = "外部改稿尚未经创建团队署名，工作仍沿用已署名的版本。".into();
    }
    if let Some(s) = error {
        data["error"] = s.into();
    }
    if let Some((draft,saved,base))=db.query_row(
        "SELECT id,text,base_rev FROM config_drafts WHERE group_id=? AND member_id=? ORDER BY rowid DESC LIMIT 1",
        params![group,member],|r|Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?,r.get::<_,String>(2)?))).optional()? {
        data["draft_id"]=draft.into();
        data["draft"]=saved.into();
        data["base_rev"]=base.into();
    }
    Ok(data)
}

pub fn save_config(
    db: &Connection,
    root: &Path,
    member: &str,
    rev: &str,
    text: &str,
) -> Result<Value> {
    save_config_with_draft(db, root, member, rev, text, "")
}

pub fn save_config_with_draft(
    db: &Connection,
    root: &Path,
    member: &str,
    rev: &str,
    text: &str,
    draft_id: &str,
) -> Result<Value> {
    persist_config(db, root, member, rev, text, "human", draft_id)
}

fn persist_config(
    db: &Connection,
    root: &Path,
    member: &str,
    rev: &str,
    text: &str,
    author: &str,
    draft_id: &str,
) -> Result<Value> {
    core_member(db, member)?;
    save(
        db,
        root,
        &Target {
            group: CORE,
            member,
            author,
            actor: None,
        },
        rev,
        text,
        draft_id,
    )
}

struct Target<'a> {
    group: &'a str,
    member: &'a str,
    author: &'a str,
    actor: Option<&'a Actor>,
}

pub(super) fn team_config(db: &Connection, root: &Path, a: &Actor, args: &Value) -> Result<Value> {
    let group = field(args, "group");
    let member = field(args, "member");
    let Some(text) = args["text"].as_str() else {
        return read(db, root, group, member);
    };
    let rev = args["rev"].as_str().context("请先读取当前配置修订")?;
    verify(text)?;
    // 角色、职责与规范由创建者署名。可用能力始终从实际角色生成。
    let offset = |heading: &str| {
        text.split_inclusive('\n')
            .take_while(|l| l.trim() != heading)
            .map(str::len)
            .sum::<usize>()
    };
    let mut body = text.to_owned();
    let generated = default_text(db, group, member)?;
    let abilities = generated
        .split_once("## 能力")
        .context("缺少能力")?
        .1
        .split_once("## 职责")
        .context("缺少职责")?
        .0;
    body.replace_range(
        offset("## 能力")..offset("## 职责"),
        &format!("## 能力{abilities}"),
    );
    save(
        db,
        root,
        &Target {
            group,
            member,
            author: &a.member,
            actor: Some(a),
        },
        rev,
        &body,
        field(args, "draft_id"),
    )
}

fn save(
    db: &Connection,
    root: &Path,
    target: &Target<'_>,
    rev: &str,
    text: &str,
    draft_id: &str,
) -> Result<Value> {
    let (group, member, author) = (target.group, target.member, target.author);
    verify(text)?;
    let file = path(root, group, member)?;
    let mut tmp = NamedTempFile::new_in(file.parent().context("缺少配置目录")?)?;
    tmp.write_all(text.as_bytes())?;
    tmp.as_file().sync_all()?;
    // 临时文件就绪后再次比较磁盘原文，覆盖外部编辑器保存和另一个窗口提交两种情况。
    let old = read_file(&file)?.unwrap_or_default();
    let current = remember(db, &old)?;
    // 人工合并后文字和修订都会改变。只替换本次处理的草稿，保留其他窗口的并发输入。
    if !draft_id.is_empty() {
        db.execute(
            "DELETE FROM config_drafts WHERE group_id=? AND member_id=? AND id=?",
            params![group, member, draft_id],
        )?;
    }
    if current != rev {
        db.execute("INSERT INTO config_drafts(id,group_id,member_id,base_rev,actual_rev,text,created_at) VALUES(?,?,?,?,?,?,?)",
            params![id("draft"),group,member,rev,current,text,now()])?;
        let mut data = read(db, root, group, member)?;
        data["conflict"] = true.into();
        return Ok(data);
    }
    let new_rev = remember(db, text)?;
    if current != new_rev
        || (group != CORE && signed(db, group, member)?.as_deref() != Some(&new_rev))
    {
        let data = json!({"group_id":group,"member_id":member,"previous":current,"rev":new_rev,"by":author});
        if let Some(actor) = target.actor {
            actor.record(db, "config.saved", data)?;
            db.execute("UPDATE groups SET rev=rev+1 WHERE id=?", [group])?;
        } else {
            event(db, "config.saved", "", member, data)?;
        }
        tmp.persist(&file)?;
    }
    read(db, root, group, member)
}

pub fn migrate_config(db: &Connection, root: &Path, member: &str, old: &str) -> Result<()> {
    core_member(db, member)?;
    verify(old)?;
    let section = |heading: &str| {
        old.split_inclusive('\n')
            .take_while(|line| line.trim() != heading)
            .map(str::len)
            .sum::<usize>()
    };
    let mut body = old.to_owned();
    let generated = default_text(db, CORE, member)?;
    let (_, abilities) = generated.split_once("## 能力").context("未生成能力段")?;
    let (abilities, _) = abilities.split_once("## 职责").context("未生成职责段")?;
    let role = section("## 角色");
    let ability = section("## 能力");
    let start =
        ability + old[ability..].find("## 能力").context("原配置缺少能力段")? + "## 能力".len();
    let end = section("## 职责");
    // 原型出厂能力逐行摘要前缀。只替换确定来自出厂内容的行，手改文字移至规范。
    const FACTORY_LINES: [&str; 14] = [
        "abc93e76d0968feca7ac",
        "cc413fb35f16225d7dda",
        "63566ad902b40d992de4",
        "ba785eb84adcae8e6fb0",
        "a83323b640d4a9266f90",
        "3636198c61f58821072e",
        "80cca7ee080056d6102c",
        "5a3dd90321c1e3e00888",
        "d7d178578f92ec0ee36e",
        "958ae153e43c59730bf1",
        "6de12ea9e7f211b0403e",
        "9363fa225ea81fa5a10e",
        "633d01b89cafde74e3ee",
        "cf6e2834c908387acfff",
    ];
    let custom = body[start..end]
        .lines()
        .filter(|line| {
            !line.trim().is_empty()
                && !FACTORY_LINES.contains(&&hash(line.trim())[..20])
                && !abilities.lines().any(|a| a.trim() == line.trim())
        })
        .map(str::to_owned)
        .collect::<Vec<_>>();
    body.replace_range(start..end, abilities);
    if member.is_empty() {
        let identity = old[role..ability].replace(
            "核心群是 e0 核心团队中直接与人类协作的 Agent 群",
            "核心群就是 e0 的核心团队，也是唯一直接与人类协作的 Agent 群",
        );
        body.replace_range(role..ability, &identity);
    }
    for line in custom {
        if !body.lines().any(|a| a.trim() == line.trim()) {
            if !body.ends_with('\n') {
                body.push('\n');
            }
            body.push_str(&line);
            body.push('\n');
        }
    }
    let before = read_config(db, root, member)?;
    let result = persist_config(
        db,
        root,
        member,
        before["rev"].as_str().context("缺少配置修订")?,
        &body,
        "personal",
        "",
    )?;
    ensure!(
        result["text"] == body && result.get("conflict").is_none(),
        "导入时配置已发生变化"
    );
    Ok(())
}

fn selected_revision(
    db: &Connection,
    root: &Path,
    group: &str,
    member: &str,
) -> Result<(String, String)> {
    // 核心群允许人类直接编辑文件。项目群只执行创建团队经宿主签发的修订。
    let (rev, error) = if group == CORE {
        let raw = path(root, group, member)
            .and_then(|p| read_file(&p))
            .and_then(|v| v.context("缺少配置文件"))
            .and_then(|s| {
                verify(&s)?;
                Ok(s)
            });
        match raw {
            Ok(text) => (remember(db, &text)?, String::new()),
            Err(e) => (String::new(), e.to_string()),
        }
    } else {
        // 未署名的项目群只阻止使用这份配置的工作。版本清单仍须能登记其他群。
        match signed(db, group, member)? {
            Some(rev) => (rev, String::new()),
            None => (String::new(), "缺少创建团队的配置修订".into()),
        }
    };
    Ok((rev, error))
}

pub(crate) fn release_revisions(db: &Connection) -> Result<Vec<Value>> {
    let root = Path::new(db.path().context("找不到配置所在目录")?)
        .parent()
        .context("缺少群配置根目录")?;
    let mut rows = query(
        db,
        "SELECT id group_id,'' member_id FROM groups WHERE status<>'released'
        UNION ALL SELECT m.group_id,m.id FROM members m JOIN groups g ON g.id=m.group_id
        WHERE g.status<>'released' AND m.status<>'disabled' ORDER BY 1,2",
        [],
    )?;
    for row in &mut rows {
        let (rev, error) =
            selected_revision(db, root, field(row, "group_id"), field(row, "member_id"))?;
        row["rev"] = json!(rev);
        if !error.is_empty() {
            row["error"] = json!(redact(&error))
        }
    }
    Ok(rows)
}

fn lock_one(
    db: &Connection,
    root: &Path,
    snapshot: &str,
    group: &str,
    member: &str,
) -> Result<Value> {
    let (rev, error) = selected_revision(db, root, group, member)?;
    db.execute("INSERT OR IGNORE INTO config_snapshots(snapshot,group_id,member_id,rev,error) VALUES(?,?,?,?,?)",params![snapshot,group,member,rev,error])?;
    Ok(json!({"member_id":member,"rev":rev,"error":error}))
}

pub fn capture(db: &Connection, root: &Path, task: &str) -> Result<()> {
    let (snapshot, group): (String, String) = db.query_row(
        "SELECT snapshot,group_id FROM tasks WHERE id=?",
        [task],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    ensure!(!snapshot.is_empty(), "未指定配置快照");
    if db.query_row("SELECT EXISTS(SELECT 1 FROM config_snapshots WHERE snapshot=? AND group_id=? AND member_id='')",params![snapshot,group],|r|r.get::<_,bool>(0))? { return Ok(()); }
    let mut versions = vec![lock_one(db, root, &snapshot, &group, "")?];
    let mut stmt = db
        .prepare("SELECT id FROM members WHERE group_id=? AND status!='disabled' ORDER BY rowid")?;
    for record in stmt.query_map([&group], |r| r.get::<_, String>(0))? {
        versions.push(lock_one(db, root, &snapshot, &group, &record?)?);
    }
    event(
        db,
        "config.snapshot",
        task,
        "",
        json!({"snapshot":snapshot,"versions":versions}),
    )?;
    Ok(())
}

pub(super) fn capture_created(
    db: &Connection,
    root: &Path,
    actor: &Actor,
    member: &str,
) -> Result<()> {
    let version = lock_one(db, root, &actor.snapshot, &actor.group, member)?;
    ensure!(version["error"] == "", "新增成员配置不可用");
    // 并行在途任务以后也可能邀请这位新成员，统一取创建时的修订。
    db.execute(
        "INSERT OR IGNORE INTO config_snapshots(snapshot,group_id,member_id,rev)
         SELECT DISTINCT t.snapshot,t.group_id,?1,?2 FROM tasks t
         JOIN config_snapshots g ON g.snapshot=t.snapshot AND g.group_id=t.group_id AND g.member_id=''
         WHERE t.group_id=?3 AND t.state IN ('queued','claimed','running','waiting')",
        params![member,version["rev"].as_str(),actor.group],
    )?;
    event(
        db,
        "config.member",
        &actor.task,
        &actor.member,
        json!({"snapshot":actor.snapshot,"version":version}),
    )?;
    Ok(())
}

pub(super) fn frozen(db: &Connection, actor: &Actor, member: &str) -> Result<String> {
    let (error,text):(String,Option<String>)=db.query_row(
        "SELECT s.error,r.text FROM config_snapshots s LEFT JOIN config_revisions r ON s.rev=r.rev
         WHERE s.snapshot=? AND s.group_id=? AND s.member_id=?",
        params![actor.snapshot,actor.group,member], |r| Ok((r.get(0)?,r.get(1)?))).context("任务缺少所需的成员配置快照")?;
    ensure!(error.is_empty(), "{error}");
    text.context("缺少配置修订正文")
}

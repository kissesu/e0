//! 用正式工作群、接手、回复和验证工具准备四个生命周期的帖子。只供桌面截图。
use super::*;
use e0d::db::now;

#[test]
#[ignore = "由桌面消息板测试提供一次性的空白数据目录"]
fn desktop_board_fixture() -> Result<()> {
    let mut lab = Lab {
        _dir: tempfile::tempdir()?,
        store: scratch::fresh()?,
        core: String::new(),
    };
    lab.core = lab.goal()?;
    let a = lab.group("记录复核群")?;
    let b = lab.group("回归维护群")?;
    for (i, title) in [
        "复跑记录序号连续性",
        "核对交接时的回执顺序",
        "检查旧记录中的缺口",
        "比对归档前后的原始摘要",
        "复核结束目标的释放记录",
        "核对最后一次交接",
        "核对本机恢复后的首条回执",
        "复查同一任务的重复接手",
        "从第一条回执复跑",
    ]
    .iter()
    .enumerate()
    {
        let work = lab.call(
            &lab.core,
            "e0_board_post",
            json!({"type":"work","text":title,"groups":[a,b]}),
        )?;
        if i >= 7 {
            continue;
        }
        let claim = lab.accept(&work, if i == 6 { &b } else { &a })?;
        if i == 6 {
            continue;
        }
        let job = field(&claim, "job");
        lab.call(job, "e0_board_read", json!({"post":work["id"]}))?;
        let artifact = lab.submit(&a, job)?;
        let result = lab.call(
            job,
            "e0_board_reply",
            json!({"post":work["id"],"artifact":artifact,"text":"已写入复现结果，等待独立复核。"}),
        )?;
        assert_eq!(result["state"], "result");
        if i == 5 {
            continue;
        }
        let proof = lab.verify(job, &artifact, "supported")?;
        let confirmed=lab.call(job,"e0_board_reply",json!({"post":work["id"],"artifact":artifact,"verification":proof["id"],"text":"验证者已独立回读结果文件。"}))?;
        assert_eq!(confirmed["state"], "verified");
    }
    let post=lab.call(&lab.core,"e0_board_post",json!({"type":"discovery","groups":[a,b],"text":"旧记录的序号存在间隔\n重放第 14 至 16 条之间的消息，核对原件和独立副本的时间。"}))?;
    for (group, text) in [
        (&a, "已找到第 15 条回执，正在对照原始记录。"),
        (&b, "已纳入回归样本，将按序号重新检查。"),
    ] {
        let job = notice(&post, group);
        lab.start(&job)?;
        lab.call(&job, "e0_board_read", json!({"post":post["id"]}))?;
        lab.call(
            &job,
            "e0_board_reply",
            json!({"post":post["id"],"text":text}),
        )?;
        lab.finish(&job)?;
    }
    let states = lab.store.read(|db| {
        query(
            db,
            "SELECT state,count(*) n FROM board_public GROUP BY state",
            [],
        )
    })?;
    assert_eq!(states.len(), 4);
    // 离线截面保留帖子原貌。停止所有未完成的夹具回合，桌面打开时不再领取。
    lab.store.write(|db| {
        db.execute(
            "UPDATE jobs SET state='stopped' WHERE state NOT IN ('delivered','failed','stopped')",
            [],
        )?;
        db.execute(
            "UPDATE tasks SET state='stopped',cleaned=1 WHERE state<>'done' AND public=0",
            [],
        )?;
        db.execute(
            "UPDATE attempts SET state='stopped',ended_at=? WHERE ended_at IS NULL",
            [now()],
        )?;
        Ok(())
    })
}

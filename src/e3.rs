// E3 专用临时实例。没有供应商可信证明通道时，任何输入都不能启用外发。
mod entry;
use super::*;
pub(crate) use entry::command;
#[cfg(test)]
pub(crate) use entry::replay;

pub fn isolated(root: &Path) -> bool {
    root.file_name()
        .and_then(|v| v.to_str())
        .is_some_and(|v| v.starts_with("e0-e3-"))
}

const LIMIT: i64 = 3;

// 仅由宿主核验后构造，不从 IPC、配置或环境反序列化。当前只有测试构造模拟值。
struct Evidence<'a> {
    provider: &'a str,
    model: &'a str,
    turn: &'a str,
    expires: i64,
    synthetic: bool,
    subscription_remaining: u32,
    extra_cost_ceiling: Option<u64>,
    paid_fallback: bool,
}

fn reserve(
    db: &Db,
    provider: &str,
    model: &str,
    turn: &str,
    proof: Option<&Evidence<'_>>,
) -> Result<std::result::Result<i64, String>> {
    let used: i64 = db.query_row(
        "select count(*) from request where scope='e3' and actor_id='audit' and target=?",
        [provider],
        |r| r.get(0),
    )?;
    let reason = if !matches!(provider, "codex" | "claude") {
        "供应商无效"
    } else if used >= LIMIT {
        "本端三回合已用尽，停止联验，不得重置"
    } else if let Some(e) = proof {
        if (e.provider, e.model, e.turn) != (provider, model, turn)
            || e.expires <= now()
            || !e.synthetic
        {
            "须重新核验本端、本模型和本回合的合成数据范围及有效期"
        } else if e.subscription_remaining == 0
            || e.extra_cost_ceiling != Some(0)
            || e.paid_fallback
        {
            "须核实订阅余额充足、额外费用上限为零且禁用付费回退"
        } else {
            // 与原回合共用业务库，预留提交后才可交接。中断、撤权、重试均不退还。
            let receipt = json!({"provider":provider,"model":model,"turn":turn,"round":used+1,"state":"reserved"});
            let n=db.execute("insert into request select ?1,instance_id,'e3','audit',?2,?3,null,?4,?5 from root
                where (select count(*) from request where scope='e3' and actor_id='audit' and target=?2)=?6
                on conflict do nothing",params![id(),provider,turn,hash(receipt.to_string()),receipt.to_string(),used])?;
            if n == 1 {
                return Ok(Ok(used + 1));
            }
            "回合已预留或计数变化，核对回执，禁止重复交接"
        }
    } else {
        "缺少可信订阅证明，须核验本端剩余额度、零额外费用、禁用付费回退及本轮合成数据范围"
    };
    Ok(Err(format!(
        "E3 {provider} 未发送（本地已预留 {used}/{LIMIT}），{reason}"
    )))
}

pub fn blocked(
    db: &Db,
    root: &Path,
    provider: &str,
    model: &str,
    turn: &str,
) -> Result<Option<String>> {
    if !isolated(root) {
        return Ok(accounts::subscription_block(provider).map(str::to_owned));
    }
    // 尚无可信供应商证明源，不能将离线演练接入真实传输。
    Ok(reserve(db, provider, model, turn, None)?.err())
}

#[cfg(test)]
fn fixture<'a>(provider: &'a str, model: &'a str, turn: &'a str) -> Evidence<'a> {
    Evidence {
        provider,
        model,
        turn,
        expires: now() + 60000,
        synthetic: true,
        subscription_remaining: 1,
        extra_cost_ceiling: Some(0),
        paid_fallback: false,
    }
}

#[cfg(test)]
pub fn simulate(db: &Db, provider: &str, model: &str, turn: &str) -> Result<i64> {
    let proof = fixture(provider, model, turn);
    Ok(reserve(db, provider, model, turn, Some(&proof))??)
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap()
        }
    }
    #[test]
    fn e3_evidence_and_interrupted_handoff() -> Result<()> {
        let root = Temp(test_dir().join(format!("e0-e3-{}", id())));
        fs::create_dir(&root.0)?;
        let mut app = App::open(root.0.clone())?;
        for (name, other) in [("codex", "claude"), ("claude", "codex")] {
            let proof = fixture(name, "fixture", "t");
            for invalid in [
                Evidence {
                    provider: other,
                    ..proof
                },
                Evidence {
                    model: "other",
                    ..proof
                },
                Evidence {
                    turn: "other",
                    ..proof
                },
                Evidence {
                    expires: now(),
                    ..proof
                },
                Evidence {
                    synthetic: false,
                    ..proof
                },
                Evidence {
                    subscription_remaining: 0,
                    ..proof
                },
                Evidence {
                    extra_cost_ceiling: None,
                    ..proof
                },
                Evidence {
                    extra_cost_ceiling: Some(1),
                    ..proof
                },
                Evidence {
                    paid_fallback: true,
                    ..proof
                },
            ] {
                assert!(reserve(&app.db, name, "fixture", "t", Some(&invalid))?.is_err());
            }
            for round in 1..=4 {
                let turn = format!("t{round}");
                let mut output = Vec::new();
                let mut granted = None;
                let permit = || -> Result<()> {
                    granted = Some(simulate(&app.db, name, "fixture", &turn)?);
                    Ok(())
                };
                let req = provider::Request {
                    dispatch: None,
                    mode: if round == 3 {
                        provider::Mode::Layout
                    } else {
                        provider::Mode::Analysis
                    },
                    model: "fixture",
                    prompt: "合成输入",
                    dir: &root.0,
                };
                // 在真实适配器写正文后断流，不向任何子进程传输。
                let result = if name == "codex" {
                    let input=b"{\"id\":1,\"result\":{}}\n{\"id\":2,\"result\":{\"modelProvider\":\"openai\",\"thread\":{\"id\":\"t\"},\"model\":\"fixture\"}}\n";
                    provider::codex(req, &input[..], &mut output, permit, |_| {
                        panic!("断流不应交付")
                    })
                } else {
                    provider::claude(
                        req,
                        &b"{\"kind\":\"ready\"}\n"[..],
                        &mut output,
                        permit,
                        |_| panic!("断流不应交付"),
                    )
                };
                let err = result.unwrap_err().to_string();
                assert_eq!(
                    String::from_utf8(output)?.contains("合成输入"),
                    round <= LIMIT
                );
                assert_eq!(granted, (round <= LIMIT).then_some(round));
                if round > LIMIT {
                    assert!(err.contains("三回合已用尽"))
                }
                drop(app);
                app = App::open(root.0.clone())?;
                assert!(simulate(&app.db, name, "fixture", &turn).is_err());
            }
            assert_eq!(app.db.query_row("select count(distinct json_extract(result_ref,'$.round')) from request where scope='e3' and target=?",[name],|r|r.get::<_,i64>(0))?,LIMIT);
        }
        Ok(())
    }
}

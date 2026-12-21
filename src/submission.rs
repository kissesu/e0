use super::*;

impl App {
    pub(super) fn restore_options(&self, project: &str, body: &V, draft: &mut V) -> Result<()> {
        let key = hash(json!([body["mode"], draft["text"]]).to_string());
        let options: Option<String> = self
            .db
            .query_row(
                "select options from pending_submission where instance_id=?1 and scope=?2
             and actor_id='local' and draft_digest=?3 order by last_used desc,rowid desc limit 1",
                params![self.instance, project, key],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(options) = options {
            draft["options"] = serde_json::from_str(&options)?;
        }
        Ok(())
    }

    pub(super) fn submission(&self, project: &str, cmd: &str, body: &V) -> Result<V> {
        let target = field(body, "target", 32)?;
        if !matches!(
            target,
            "project" | "create" | "executeTask" | "ask" | "note" | "goal" | "remember"
        ) || (project == "global") != (target == "project")
        {
            return Err("提交范围无效".into());
        }
        if cmd == "ackSubmission" {
            // 迟到的确认只能清除原号，且必须已有对应业务收据。
            self.db.execute(
                "delete from pending_submission as p
                 where instance_id=?1 and scope=?2 and actor_id='local' and target=?3 and request_id=?4
                 and exists(select 1 from request r where r.instance_id=p.instance_id
                   and r.scope=p.scope and r.actor_id=p.actor_id and r.target=p.target
                   and r.request_id=p.request_id and r.args_digest=p.args_digest and r.result_ref is not null)",
                params![self.instance,project,target,field(body,"request",80)?],
            )?;
            return Ok(V::Null);
        }
        let args = &body["args"];
        if !args.is_object() {
            return Err("提交参数无效".into());
        }
        let digest = hash(args.to_string());
        let (draft, options) = match target {
            "create" => (
                json!(["task", args["title"]]),
                json!({
                    "priority":args["priority"],"parent":args["parent"],"deps":args["deps"],
                    "exercise":args["exercise"],"protected":args["protected"]
                }),
            ),
            "executeTask" => (
                json!([
                    format!("run-{}", field(args, "attempt", 64)?),
                    args["supplement"]
                ]),
                json!({"model":args["model"],"provider":args["provider"]}),
            ),
            "ask" => (
                json!([format!("ask-{}", field(args, "id", 64)?), args["question"]]),
                json!({"model":args["model"],"provider":args["provider"]}),
            ),
            _ => (V::Null, V::Null),
        };
        // 服务单写，插入提交后才允许页面发起业务调用。
        self.db.execute(
            "insert into pending_submission values(?1,?2,'local',?3,?4,?5,?6,?7,?8)
             on conflict(instance_id,scope,actor_id,target,args_digest) do update set last_used=excluded.last_used",
            params![self.instance, project, target, digest, id(),hash(draft.to_string()),options.to_string(),now()],
        )?;
        let request: String = self.db.query_row(
            "select request_id from pending_submission where instance_id=?1 and scope=?2
             and actor_id='local' and target=?3 and args_digest=?4",
            params![self.instance, project, target, digest],
            |r| r.get(0),
        )?;
        Ok(V::String(request))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn lost_responses_across_projects_and_restart() -> Result<()> {
        let dir = Temp(env::temp_dir().join(id()));
        fs::create_dir(&dir.0)?;
        let mut app = App::open(dir.0.clone())?;
        let project = |name: &str| json!({"cmd":"project","project":"global","request":id(),"body":{"name":name}});
        let p = app.call(&project("甲"))?["id"].clone();
        let q = app.call(&project("乙"))?["id"].clone();
        let reserve = |scope: &V, target: &str, args: &V| json!({"cmd":"reserveSubmission","project":scope,"body":{"target":target,"args":args}});
        let args = json!({"title":"同名卡","priority":3});
        let key = reserve(&p, "create", &args);
        let first = app.call(&key)?;
        let ack =
            json!({"cmd":"ackSubmission","project":p,"body":{"target":"create","request":first}});
        app.call(&ack)?;
        assert_eq!(app.call(&key)?, first);
        let create = json!({"cmd":"create","project":p,"body":args,"request":first});
        let task = app.call(&create)?;
        let other = app.call(&reserve(&q, "create", &args))?;
        assert_ne!(other, first);
        app.call(&json!({"cmd":"create","project":q,"body":args,"request":other}))?;
        assert_ne!(
            app.call(&reserve(&p, "create", &json!({"title":"另一张"})))?,
            first
        );
        assert_eq!(app.call(&key)?, first);

        let attempt = id();
        let managed = reserve(
            &p,
            "executeTask",
            &json!({"id":task["id"],"attempt":attempt,"supplement":"执行补充","model":"fixture","provider":"codex"}),
        );
        let managed_key = app.call(&managed)?;
        let question = json!({"id":task["id"],"rev":1,"provider":"codex","model":"fixture","question":"合成问题"});
        let ask = reserve(&p, "ask", &question);
        let request = app.call(&ask)?;
        let mut preview =
            json!({"project":p,"cmd":"ask","body":question,"request":request,"preview":app.owner});
        let ticket = app.call(&preview)?["ticket"].clone();
        let sent = app.call(
            &json!({"project":p,"cmd":"ask","body":question,"request":request,"ticket":ticket}),
        )?;
        assert_eq!(app.call(&preview)?["cached"], sent);
        drop(app);

        let mut app = App::open(dir.0.clone())?;
        for (mode, text, option, expected) in [
            (
                format!("run-{attempt}"),
                "执行补充",
                "model",
                json!("fixture"),
            ),
            ("task".to_string(), "同名卡", "priority", json!(3)),
            (
                format!("ask-{}", task["id"].as_str().unwrap()),
                "合成问题",
                "model",
                json!("fixture"),
            ),
        ] {
            app.call(
                &json!({"cmd":"saveDraft","project":p,"body":{"mode":mode,"text":text,"rev":0}}),
            )?;
            let draft = app.call(&json!({"cmd":"draft","project":p,"body":{"mode":mode}}))?;
            assert_eq!(draft["options"][option], expected);
        }
        assert_eq!(app.call(&key)?, first);
        assert_eq!(app.call(&create)?, task);
        assert_eq!(app.call(&reserve(&q, "create", &args))?, other);
        assert_eq!(app.call(&managed)?, managed_key);
        assert_eq!(app.call(&ask)?, request);
        preview["preview"] = json!(app.owner);
        assert_eq!(app.call(&preview)?["cached"], sent);
        for scope in [&p, &q] {
            let board = app.call(&json!({"cmd":"read","project":scope,"body":{}}))?;
            assert_eq!(board["tasks"].as_array().unwrap().len(), 1);
        }
        let history = app.call(&json!({"cmd":"history","project":p,"body":{"id":task["id"]}}))?;
        assert_eq!(history.as_array().unwrap().len(), 1);
        assert_eq!(history[0]["status"], "cancelled");
        app.call(&ack)?;
        let next = app.call(&key)?;
        assert_ne!(first, next);
        app.call(&ack)?;
        assert_eq!(app.call(&key)?, next);
        Ok(())
    }
}

use super::*;
use crate::{environment, native};
use std::collections::BTreeSet;

pub(super) fn identity(path: &Path) -> Result<Value> {
    if !path.try_exists()? {
        fs::create_dir(path)?;
    }
    ensure!(
        path.symlink_metadata()?.is_dir() && fs::read_dir(path)?.next().is_none(),
        "请为账号核对指定独立空目录"
    );
    // 官方客户端直接借用登录。运行期目录、日志和登录链接均在本次调用内释放。
    let tmp = tempfile::Builder::new()
        .prefix("study-")
        .tempdir_in(path.canonicalize()?)?;
    let out = native::isolated_identity(tmp.path())?;
    tmp.close()?;
    Ok(out)
}

pub(crate) struct Isolation {
    root: PathBuf,
    policy: Value,
    deny: Vec<PathBuf>,
}

impl Isolation {
    pub(crate) fn load(store: &Store) -> Result<Option<Self>> {
        let marker = store.root.join("study.json");
        let has=store.read(|db|Ok(db.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type='table' AND name='study_policy')",[],|r|r.get::<_,bool>(0))?))?;
        if !has && !marker.try_exists()? {
            return Ok(None);
        }
        ensure!(
            has && marker.symlink_metadata()?.is_file(),
            "研究隔离登记不完整"
        );
        let registered: Value = serde_json::from_slice(&fs::read(&marker)?)?;
        let mut policy: Value = store.read(|db| {
            let text: String =
                db.query_row("SELECT data FROM study_policy WHERE id=1", [], |r| r.get(0))?;
            Ok(serde_json::from_str(&text)?)
        })?;
        let expected = policy
            .as_object_mut()
            .context("研究权限无效")?
            .remove("policy_hash")
            .context("研究权限缺少摘要")?;
        ensure!(
            policy["format"] == 1
                && policy["dataset"] == store.dataset
                && registered["dataset"] == store.dataset
                && registered["policy_hash"] == expected
                && expected == digest(&policy)?
                && policy["workspace"] == json!(environment::work(&store.root, "core")),
            "实验副本与冻结的工作范围不一致"
        );
        policy["policy_hash"] = expected;
        let mut deny: BTreeSet<PathBuf> =
            serde_json::from_value(policy["protected_roots"].clone())?;
        ensure!(
            deny.iter()
                .any(|p| store.root.starts_with(p) && store.root != *p),
            "实验区域未隔离"
        );
        // 即使启动者设置了空 HOME，也不能从原生工具读取本机其他用户资料、正式库或临时副本。
        for path in ["/Users", "/home", "/private/tmp", "/private/var/folders"] {
            if Path::new(path).try_exists()? {
                deny.insert(Path::new(path).canonicalize()?);
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            let user = PathBuf::from(home);
            if user.is_dir() {
                deny.insert(user.canonicalize()?);
            }
        }
        deny.insert(store.root.clone());
        for path in &deny {
            ensure!(
                path.parent().is_some() && path.canonicalize()? == *path,
                "实验保护目录已改变"
            );
        }
        Ok(Some(Self {
            root: store.root.clone(),
            policy,
            deny: deny.into_iter().collect(),
        }))
    }

    pub(crate) fn ready(&self, db: &Connection) -> Result<()> {
        let s = one(
            db,
            "SELECT model,effort,provider,default_grant FROM settings",
            [],
        )?;
        ensure!(
            s["provider"] == "codex"
                && s["model"] == self.policy["model"]
                && s["effort"] == self.policy["effort"]
                && parsed(field(&s, "default_grant"))["roots"] == json!([])
                && !db.prepare("SELECT 1 FROM sessions LIMIT 1")?.exists([])?,
            "试验运行条件或会话不符合冻结范围"
        );
        for rev in self.policy["revisions"]
            .as_array()
            .context("缺少成员清单")?
        {
            let config = ensemble::read_config(db, &self.root, field(rev, "member_id"))?;
            ensure!(
                config["rev"] == rev["rev"] && config["error"].is_null(),
                "实际配置与冻结修订不符"
            );
        }
        ensure!(
            json!(ensemble::active_abilities(db)?) == self.policy["abilities"],
            "能力清单发生变化"
        );
        for item in self.policy["installed"]
            .as_array()
            .context("缺少装载清单")?
        {
            let row = one(
                db,
                "SELECT v.path,v.id,v.hash FROM artifacts v JOIN abilities a ON v.id=a.artifact
                WHERE a.id=? AND a.hash=v.hash AND v.status='已验证'",
                [field(item, "id")],
            )?;
            let file = Path::new(required(&row, "path")?);
            environment::managed(&self.root, file)?;
            let folder = self.root.join("artifacts").join(required(&row, "id")?);
            ensure!(
                file.parent() == Some(folder.as_path())
                    && fs::read_dir(folder)?.count() == 1
                    && row["hash"] == item["hash"]
                    && environment::digest(file)? == item["hash"],
                "装载的能力内容已改变"
            );
        }
        let version: Option<String> = db.query_row(
            "SELECT (SELECT release_id FROM release_choices ORDER BY seq DESC LIMIT 1)",
            [],
            |r| r.get(0),
        )?;
        event(
            db,
            "study.ready",
            "",
            "host",
            json!({"build":build(),"release_id":version,
            "source_build":self.policy["source_build"],"source_release":self.policy["release_id"],
            "policy_hash":self.policy["policy_hash"],"config_hash":self.policy["config_hash"],
            "knowledge_hash":self.policy["knowledge_hash"],"abilities":self.policy["abilities"]}),
        )?;
        Ok(())
    }

    pub(crate) fn secure(&self, req: &mut native::Request, provider: &str) -> Result<()> {
        // 对照实验固定离线、只用订阅额度，条件可重复。这是实验条件，不是成员权限。
        req.network = false;
        req.runtimes = native::Runtimes::default();
        req.allow_overage = false;
        ensure!(
            provider == "codex"
                && req.ephemeral
                && req.session.is_none()
                && req.model == self.policy["model"]
                && req.effort == self.policy["effort"],
            "回合与试验预先约定的条件不符"
        );
        for p in std::iter::once(&req.cwd)
            .chain(&req.writable_roots)
            .chain(&req.readable_roots)
        {
            ensure!(
                p.canonicalize()? == *p && p.starts_with(&self.root),
                "实验资料不能挂载外部路径"
            );
        }
        ensure!(
            req.writable_roots
                .iter()
                .all(|p| p.starts_with(self.root.join("drafts"))),
            "实验授权不含额外可写目录"
        );
        for p in &self.deny {
            ensure!(p.canonicalize()? == *p, "实验保护目录已改变");
        }
        req.deny_roots = self.deny.clone();
        req.identity = self.policy["identity"].as_str().map(str::to_owned);
        Ok(())
    }

    pub(crate) fn check_identity(&self, db: &Connection, identity: &str) -> Result<()> {
        ensure!(
            self.policy["identity"]
                .as_str()
                .is_none_or(|id| id == identity)
                && !db
                    .prepare("SELECT 1 FROM attempts WHERE identity<>'' AND identity<>? LIMIT 1")?
                    .exists([identity])?,
            "同一实验副本不能混用账号"
        );
        Ok(())
    }
}

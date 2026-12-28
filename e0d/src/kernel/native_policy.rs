use crate::native::{Request, home};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

pub(crate) struct Policy {
    pub id: String,
    pub cwd: PathBuf,
    pub roots: Vec<PathBuf>,
    network: bool,
    profile: Value,
}

fn absolute(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "沙箱路径必须是绝对路径");
    let p =
        fs::canonicalize(path).with_context(|| format!("无法读取授权路径 {}", path.display()))?;
    ensure!(
        !p.to_string_lossy().contains(['*', '?', '[', ']']),
        "授权目录名称包含原生权限模式字符"
    );
    Ok(p)
}

impl Policy {
    pub fn new(req: &Request, isolated: bool) -> Result<Self> {
        let cwd = absolute(&req.cwd)?;
        let home = absolute(&req.home)?;
        ensure!(cwd.is_dir(), "工作环境不存在");
        let mut fs = json!({":root":"read"});
        let mut private = vec![home];
        for p in &req.deny_roots {
            private.push(absolute(p)?);
        }
        // 客户端自身在沙箱外处理登录。成员的原生命令不得读取其他会话或认证文件。
        // 索引和日志的文件名可能随客户端升级改变。按身份目录隔离，再恢复工具的只读入口。
        let sources = home::sources()?;
        let mut protected = sources.clone();
        for source in &sources {
            for name in [
                "auth.json",
                "config.toml",
                "sessions",
                "archived_sessions",
                "history.jsonl",
                ".credentials.json",
                "projects",
                "log",
                "logs",
            ] {
                let path = source.join(name);
                if path.is_symlink() {
                    protected.push(path.canonicalize()?);
                }
            }
        }
        if let Some(user) = env::var_os("HOME") {
            let settings = PathBuf::from(user).join(".claude.json");
            protected.push(settings.canonicalize().unwrap_or(settings));
        }
        for path in private.iter().chain(protected.iter()) {
            let name = path.to_str().context("私有路径编码无效")?;
            ensure!(
                !name.contains(['*', '?', '[', ']']),
                "身份目录名称包含原生权限模式字符"
            );
            fs[name] = json!("deny");
        }
        for source in sources.iter().filter(|_| !isolated) {
            for name in home::TOOLS.iter().copied().chain(["commands", "bin"]) {
                let asset = source.join(name);
                if asset.try_exists()? && !asset.is_symlink() {
                    fs[asset.to_str().context("工具路径编码无效")?] = json!("read");
                }
            }
        }
        let mut roots = vec![];
        for (path, mode) in req
            .readable_roots
            .iter()
            .map(|p| (p, "read"))
            .chain(std::iter::once((&cwd, "write")))
            .chain(req.writable_roots.iter().map(|p| (p, "write")))
        {
            let path = absolute(path)?;
            ensure!(
                !private
                    .iter()
                    .chain(protected.iter())
                    .any(|p| p.starts_with(&path))
                    && !path.starts_with(&private[0])
                    && !protected.iter().any(|p| path.starts_with(p)),
                "授权路径覆盖受保护的配置、身份或记录"
            );
            fs[path.to_str().context("授权路径编码无效")?] = json!(mode);
            if mode == "write" && path != cwd && !roots.contains(&path) {
                roots.push(path)
            }
        }
        // 使用每回合唯一名称，防止本机已有同名配置合并额外授权。
        Ok(Self {
            id: format!("e0-{}", uuid::Uuid::new_v4().simple()),
            cwd,
            roots,
            network: req.network,
            profile: json!({"filesystem":fs,"network":{"enabled":req.network}}),
        })
    }

    pub fn evidence(&self, req: &Request) -> Value {
        let digest = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|p| crate::db::sha(p.as_os_str().as_encoded_bytes()))
                .collect::<Vec<_>>()
        };
        json!({"kind":"study.permission","profile":self.id,"profile_hash":crate::db::sha(self.profile.to_string()),
            "cwd":self.cwd,"readable_hashes":digest(&req.readable_roots),"protected_hashes":digest(&req.deny_roots),
            "writable":self.roots,"network":self.network,"overage":req.allow_overage,
            "ephemeral":req.ephemeral,"approval":"never","user_config":false})
    }

    /// `external` 为借用配置里的外接工具名。浏览器、后台操控电脑等运行在命令沙箱之外，
    /// 照常交给成员。回合不向人类征询，这些工具的调用直接放行，回执照常记录。
    pub fn thread_params(
        &self,
        request: &Request,
        model: &str,
        effort: &str,
        external: &[String],
    ) -> Result<Value> {
        // 客户端刷新登录后会不带会话选择重建配置，权限表必须同时设为默认，否则回合中途失败。
        let mut v = json!({
            "model":model,"modelProvider":"openai","cwd":self.cwd,
            "runtimeWorkspaceRoots":[self.cwd],"approvalPolicy":"never","permissions":self.id,
            "config":{"permissions":{(&self.id):self.profile},"default_permissions":self.id,
                "model_reasoning_effort":effort}
        });
        if !external.is_empty() {
            v["config"]["mcp_servers"] = external
                .iter()
                .map(|name| {
                    (
                        name.clone(),
                        json!({"default_tools_approval_mode":"approve"}),
                    )
                })
                .collect();
        }
        if let Some(id) = &request.session {
            ensure!(!request.ephemeral, "临时会话不续接已有成员会话");
            v["threadId"] = json!(id);
            v["excludeTurns"] = json!(true);
        } else {
            let mut tools = request.tools.clone();
            for tool in &mut tools {
                ensure!(
                    tool["name"].is_string() && tool["inputSchema"].is_object(),
                    "成员工具缺少名称或输入定义"
                );
                tool["type"] = json!("function");
            }
            v["ephemeral"] = json!(request.ephemeral);
            // app-server 拒绝无命名空间的延迟函数，回调仍按原始工具名核验。
            let (deferred, mut visible): (Vec<_>, Vec<_>) =
                tools.into_iter().partition(|t| t["deferLoading"] == true);
            if !deferred.is_empty() {
                visible.push(json!({"type":"namespace","name":"e0","description":"本回合获授权的 e0 群、成员、任务和目标协作工具","tools":deferred}));
            }
            v["dynamicTools"] = json!(visible);
            v["allowProviderModelFallback"] = json!(false);
        }
        Ok(v)
    }

    pub fn verify(&self, thread: &Value, model: &str) -> Result<()> {
        ensure!(
            thread["model"] == model && thread["modelProvider"] == "openai",
            "原生客户端实际模型或供应商与选择不符"
        );
        ensure!(
            thread["approvalPolicy"] == "never"
                && thread["activePermissionProfile"]["id"] == self.id,
            "原生客户端未应用本次授权"
        );
        ensure!(
            thread["cwd"] == json!(self.cwd)
                && thread["runtimeWorkspaceRoots"] == json!([self.cwd]),
            "原生客户端返回了其他工作目录"
        );
        let sandbox = &thread["sandbox"];
        ensure!(
            sandbox["type"] == "workspaceWrite"
                && sandbox["networkAccess"] == self.network
                && sandbox["excludeTmpdirEnvVar"] == true
                && sandbox["excludeSlashTmp"] == true,
            "原生沙箱网络或临时目录权限不符"
        );
        for p in sandbox["writableRoots"]
            .as_array()
            .context("原生沙箱未返回可写根")?
        {
            let root = absolute(Path::new(p.as_str().context("无效的可写路径")?))?;
            ensure!(
                root == self.cwd || self.roots.contains(&root),
                "原生沙箱返回授权外的可写路径"
            );
        }
        Ok(())
    }
}

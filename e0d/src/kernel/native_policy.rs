//! App Server 留在沙箱外。原生命令、交互进程和补丁共用仅绑定本次执行器的文件系统。
use super::sandbox::Sandbox;
use crate::native::Request;
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::path::PathBuf;

pub(crate) struct Policy {
    pub id: String,
    pub sandbox: Sandbox,
    pub environments: Value,
    pub policy: Value,
}

impl Policy {
    pub fn new(req: &Request, isolated: bool) -> Result<Self> {
        let sandbox = Sandbox::member(req, isolated)?;
        let environments =
            json!([{"environmentId":"e0","cwd":sandbox.cwd,"runtimeWorkspaceRoots":[sandbox.cwd]}]);
        let policy = json!({"type":"externalSandbox","networkAccess":if req.network {"enabled"} else {"restricted"}});
        Ok(Self {
            id: format!("e0-{}", uuid::Uuid::new_v4().simple()),
            sandbox,
            environments,
            policy,
        })
    }

    pub fn evidence(&self, req: &Request) -> Value {
        let digest = |paths: &[PathBuf]| {
            paths
                .iter()
                .map(|p| crate::db::sha(p.as_os_str().as_encoded_bytes()))
                .collect::<Vec<_>>()
        };
        json!({"kind":"study.permission","profile":self.id,"profile_hash":self.sandbox.digest,
            "cwd":self.sandbox.cwd,"readable_hashes":digest(&req.readable_roots),"protected_hashes":digest(&req.deny_roots),
            "writable":req.writable_roots,"network":req.network,"overage":req.allow_overage,"runtimes":req.runtimes,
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
        // thread/start 和 resume 不接受 externalSandbox，先选定唯一的 e0 执行器，
        // 再用 thread/settings/update 设置并核实策略，最后随 turn/start 再次提交。
        let mut v = json!({
            "model":model,"modelProvider":"openai","cwd":self.sandbox.cwd,
            "runtimeWorkspaceRoots":[self.sandbox.cwd],"approvalPolicy":"never","environments":self.environments,
            "config":{"model_reasoning_effort":effort,
                "features":{"hooks":false,"shell_snapshot":false,"shell_snapshot_v2":false,
                    "executor_capability_discovery":false,"executor_capability_discovery_v2":false,
                    "deferred_executor":false,"reuse_executor_config_for_mcp":false}}
        });
        if !request.network {
            v["config"]["web_search"] = json!("disabled");
        }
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

    /// 0.180 的 environment/info 返回本地文件 URI，线程设置返回普通绝对路径。
    pub fn verify_executor(&self, info: &Value) -> Result<()> {
        ensure!(
            info["shell"]["path"]
                .as_str()
                .is_some_and(|s| std::path::Path::new(s).is_absolute()),
            "Codex 命令执行器没有返回可用的 Shell"
        );
        let uri = info["cwd"]
            .as_str()
            .and_then(|v| v.strip_prefix("file://"))
            .context("Codex 命令执行器没有返回本地目录")?;
        let mut parts = uri.split('%');
        let mut decoded = parts.next().unwrap_or_default().as_bytes().to_vec();
        for part in parts {
            let (hex, tail) = part.split_at_checked(2).context("命令目录 URI 编码无效")?;
            decoded.push(u8::from_str_radix(hex, 16).context("命令目录 URI 编码无效")?);
            decoded.extend_from_slice(tail.as_bytes());
        }
        ensure!(
            decoded == self.sandbox.cwd.as_os_str().as_encoded_bytes(),
            "Codex 命令执行器工作目录不符，未派发回合"
        );
        Ok(())
    }

    pub fn verify(&self, thread: &Value, model: &str) -> Result<()> {
        ensure!(
            thread["model"] == model && thread["modelProvider"] == "openai",
            "原生客户端实际模型或供应商与选择不符"
        );
        ensure!(
            thread["approvalPolicy"] == "never"
                && thread["thread"]["environments"] == self.environments,
            "Codex 未选定本次 e0 命令执行器"
        );
        ensure!(
            thread["cwd"] == json!(self.sandbox.cwd)
                && thread["runtimeWorkspaceRoots"] == json!([self.sandbox.cwd]),
            "原生客户端返回了其他工作目录"
        );
        Ok(())
    }

    pub fn settings(&self, session: &str) -> Value {
        json!({"threadId":session,"approvalPolicy":"never","environments":self.environments,
            "sandboxPolicy":self.policy,"cwd":self.sandbox.cwd})
    }

    pub fn verify_settings(&self, settings: &Value, model: &str) -> Result<()> {
        ensure!(
            settings["model"] == model
                && settings["modelProvider"] == "openai"
                && settings["approvalPolicy"] == "never"
                && settings["environments"] == self.environments
                && settings["cwd"] == json!(self.sandbox.cwd)
                && settings["sandboxPolicy"] == self.policy,
            "Codex 未确认 e0 沙箱或网络授权，未派发回合"
        );
        Ok(())
    }
}

//! 只认当前包内的实际可执行文件和资源。源码摘要不替代程序摘要。
use crate::db::{build, required, sha};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

pub(super) fn executable(app: &Path) -> PathBuf {
    app.join("Contents/Resources/e0d")
}

pub(crate) fn packaged(exe: &Path) -> Option<&Path> {
    exe.ends_with("Contents/Resources/e0d")
        .then(|| exe.ancestors().nth(3))
        .flatten()
}

fn tree(root: &Path) -> Result<String> {
    fn visit(root: &Path, dir: &Path, entries: &mut Vec<(String, String)>) -> Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            let kind = entry.file_type()?;
            if kind.is_dir() {
                visit(root, &path, entries)?;
            } else {
                ensure!(kind.is_file(), "运行目录包含非普通文件");
                let name = path
                    .strip_prefix(root)?
                    .to_str()
                    .context("资源名称不是 UTF-8")?;
                entries.push((name.to_owned(), sha(fs::read(path)?)));
            }
        }
        Ok(())
    }
    ensure!(root.symlink_metadata()?.is_dir(), "运行资源目录已改变");
    let mut entries = Vec::new();
    visit(root, root, &mut entries)?;
    entries.sort_unstable();
    Ok(sha(serde_json::to_vec(&entries)?))
}

fn check_git(file: &Path, manifest: &Value) -> Result<()> {
    // 已安装的早期版本没有随包 Git，仍允许核对它并执行恢复。
    if manifest.get("git_hash").is_none() && manifest.get("git_version").is_none() {
        ensure!(!file.try_exists()?, "同包 Git 缺少版本登记");
        return Ok(());
    }
    let hash = required(manifest, "git_hash")?;
    let version = required(manifest, "git_version")?;
    let info = file.symlink_metadata().context("缺少同包 Git")?;
    ensure!(
        info.is_file() && info.permissions().mode() & 0o111 != 0 && file.canonicalize()? == file,
        "同包 Git 不是可执行的独立文件"
    );
    ensure!(
        !version.contains(char::is_whitespace) && sha(fs::read(file)?) == hash,
        "同包 Git 版本或摘要与登记不符"
    );
    Ok(())
}

fn check_funnel(file: &Path, manifest: &Value) -> Result<()> {
    // 回退时还要能核对未内置 tsnet 的原安装包。
    if manifest.get("funnel_hash").is_none() && !file.try_exists()? {
        return Ok(());
    }
    let metadata = file.symlink_metadata().context("缺少手机访问组件")?;
    ensure!(
        metadata.is_file()
            && metadata.permissions().mode() & 0o111 != 0
            && required(manifest, "funnel_hash")? == sha(fs::read(file)?),
        "手机访问组件或摘要与登记不符"
    );
    Ok(())
}

fn contents(app: &Path) -> Result<Value> {
    let dir = app.join("Contents/Resources");
    ensure!(dir.canonicalize()? == dir, "应用的资源目录不能经过链接");
    for name in [
        "e0d",
        "release.json",
        "app/dist/main.cjs",
        "runtime/claude.mjs",
    ] {
        ensure!(
            dir.join(name).symlink_metadata()?.is_file(),
            "应用运行文件无效"
        );
    }
    let manifest: Value = serde_json::from_slice(&fs::read(dir.join("release.json"))?)?;
    for field in [
        "build",
        "source_hash",
        "lock_hash",
        "desktop_hash",
        "main_hash",
        "bridge_hash",
    ] {
        let value = required(&manifest, field)?;
        ensure!(
            value.len() == 64 && value.bytes().all(|x| x.is_ascii_hexdigit()),
            "程序摘要格式无效"
        );
    }
    let pkg: Value = serde_json::from_slice(&fs::read(dir.join("app/package.json"))?)?;
    ensure!(
        pkg["name"] == "e0"
            && pkg["main"] == "dist/main.cjs"
            && pkg["version"] == required(&manifest, "version")?,
        "桌面版本或入口不符"
    );
    ensure!(
        manifest["build"] == sha(fs::read(dir.join("e0d"))?)
            && manifest["main_hash"] == sha(fs::read(dir.join("app/dist/main.cjs"))?)
            && manifest["desktop_hash"] == tree(&dir.join("app"))?
            && manifest["bridge_hash"] == tree(&dir.join("runtime"))?,
        "程序、桌面或桥接内容与版本登记不符"
    );
    check_git(&dir.join("runtime/git/bin/git"), &manifest)?;
    check_funnel(&dir.join("runtime/e0-funnel"), &manifest)?;
    Ok(manifest)
}

pub(super) fn inspect(app: &Path) -> Result<Value> {
    ensure!(
        app.extension().is_some_and(|v| v == "app")
            && app.symlink_metadata()?.is_dir()
            && app.canonicalize()? == app,
        "需要本机应用包的实际绝对路径"
    );
    ensure!(
        Command::new("/usr/bin/codesign")
            .args([
                "--verify",
                "--strict",
                "--deep",
                "-R=identifier \"local.e0\""
            ])
            .arg(app)
            .output()?
            .status
            .success(),
        "应用标识或签名核对失败"
    );
    ensure!(
        Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(executable(app))
            .output()?
            .status
            .success(),
        "宿主签名核对失败"
    );
    contents(app)
}

/// 每个已加载的实例只登记自身。应用目录在移交时可能已经换成另一个包。
pub fn manifest() -> Result<Value> {
    static LOADED: OnceLock<Value> = OnceLock::new();
    if let Some(value) = LOADED.get() {
        return Ok(value.clone());
    }
    let exe = std::env::current_exe()?;
    let value = if let Some(app) = packaged(&exe) {
        let v = contents(app)?;
        required(&v, "funnel_hash")?;
        ensure!(
            v["build"] == build() && v["protocol"] == 1 && v["data_format"] == 1,
            "当前程序与登记的构建或格式不符"
        );
        ensure!(
            v["git_hash"].as_str() == option_env!("E0_GIT_SHA256"),
            "当前程序未绑定登记的 Git"
        );
        v
    } else {
        json!({"build":build(),"version":env!("CARGO_PKG_VERSION"),"protocol":1,"data_format":1,
            "commit":"","tree":"","source_hash":"","lock_hash":"","desktop_hash":"","main_hash":"","bridge_hash":""})
    };
    Ok(LOADED.get_or_init(|| value).clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_component_must_match_the_signed_release() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("e0-funnel");
        let meta = json!({"funnel_hash":sha("自带组件")});
        check_funnel(&path, &json!({}))?;
        assert!(check_funnel(&path, &meta).is_err());
        fs::write(&path, "自带组件")?;
        assert!(check_funnel(&path, &meta).is_err());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700))?;
        check_funnel(&path, &meta)?;
        assert!(check_funnel(&path, &json!({})).is_err());
        fs::write(&path, "其他程序")?;
        assert!(check_funnel(&path, &meta).is_err());
        Ok(())
    }

    #[test]
    fn git_entry_requires_complete_metadata_digest_and_executable_file() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("missing");
        check_git(&missing, &json!({}))?;
        let git = Path::new("/usr/bin/git").canonicalize()?;
        let hash = sha(fs::read(&git)?);
        let meta = json!({"git_version":"2.56.1","git_hash":hash});
        check_git(&git, &meta)?;
        assert!(check_git(&missing, &meta).is_err());
        for bad in [
            json!({}),
            json!({"git_version":"2.56.1"}),
            json!({"git_hash":hash}),
            json!({"git_version":null,"git_hash":hash}),
            json!({"git_version":"2.56.1","git_hash":sha("其他内容")}),
        ] {
            assert!(check_git(&git, &bad).is_err());
        }
        let ordinary = tempfile::NamedTempFile::new_in(dir.path())?;
        assert!(
            check_git(
                ordinary.path(),
                &json!({"git_version":"2.56.1","git_hash":sha("")})
            )
            .is_err()
        );
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&git, &link)?;
        assert!(check_git(&link, &meta).is_err());
        Ok(())
    }
}

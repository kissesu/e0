// 每次尝试只允许一次固定写入。调用者无法通过工具参数指定路径和内容。
use super::*;
use std::os::unix::fs::{FileExt, OpenOptionsExt};

fn verify(file: &fs::File, path: &Path, expected: &str) -> Result<()> {
    let open = file.metadata()?;
    let current = path.symlink_metadata()?;
    if !open.is_file()
        || open.nlink() != 1
        || open.len() != expected.len() as u64
        || (open.dev(), open.ino()) != (current.dev(), current.ino())
    {
        return Err("文件已替换或存在额外链接".into());
    }
    let mut data = vec![0; expected.len()];
    file.read_exact_at(&mut data, 0)?;
    if data != expected.as_bytes() {
        return Err("文件内容已改变".into());
    }
    Ok(())
}

fn open(path: &Path, write: bool) -> Result<fs::File> {
    Ok(fs::OpenOptions::new()
        .read(true)
        .write(write)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?)
}

pub(super) fn apply(
    owned: &Path,
    attempt: &str,
    writer: &str,
    mut check: impl FnMut() -> Result<()>,
) -> Result<()> {
    let worker = owned.join("worker");
    let owner = owned.join("owner");
    let marker = owned.join("managed-writer");
    let layout = worker.join("layout.json");
    let directory = || -> Result<()> {
        if writer.trim().is_empty()
            || attempt.trim().is_empty()
            || owned.file_name().and_then(|v| v.to_str()) != Some(attempt)
            || owned.is_symlink()
            || worker.is_symlink()
        {
            return Err("缺少执行写者或原工作区".into());
        }
        Ok(())
    };
    check()?;
    directory()?;
    let token = open(&owner, false)?;
    verify(&token, &owner, attempt)?;
    write_new(marker.clone(), writer)?;
    let claim = open(&marker, false)?;
    let file = open(&layout, true)?;
    let validate = |value| -> Result<()> {
        directory()?;
        verify(&token, &owner, attempt)?;
        verify(&claim, &marker, writer)?;
        verify(&file, &layout, value)
    };
    validate(BEFORE)?;
    check()?;
    validate(BEFORE)?;
    file.write_all_at(AFTER.as_bytes(), 0)?;
    file.sync_all()?;
    check()?;
    validate(AFTER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    struct Temp(PathBuf);
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn only_current_writer_once() -> Result<()> {
        let attempt = id();
        let root = Temp(env::temp_dir().join(&attempt));
        let dir = &root.0;
        fs::create_dir(dir)?;
        fs::create_dir(dir.join("worker"))?;
        fs::write(dir.join("owner"), &attempt)?;
        let file = dir.join("worker/layout.json");
        fs::write(&file, BEFORE)?;
        assert!(apply(dir, &attempt, "", || Ok(())).is_err());
        assert!(apply(dir, "其他尝试", "w", || Ok(())).is_err());
        assert!(apply(dir, &attempt, "旧写者", || Err("写者失效".into())).is_err());
        assert_eq!(fs::read_to_string(&file)?, BEFORE);
        apply(dir, &attempt, "w", || Ok(()))?;
        assert_eq!(fs::read_to_string(&file)?, AFTER);
        fs::write(&file, BEFORE)?;
        assert!(apply(dir, &attempt, "w", || Ok(())).is_err());
        assert!(apply(dir, &attempt, "第二写者", || Ok(())).is_err());
        assert_eq!(fs::read_to_string(&file)?, BEFORE);
        Ok(())
    }
    #[test]
    fn recheck_at_side_effect_and_completion() -> Result<()> {
        for case in [
            "替换",
            "符号链接",
            "硬链接",
            "换写者",
            "撤权",
            "到期",
            "篡改",
            "暂停",
            "替换归属",
        ] {
            let attempt = id();
            let root = Temp(env::temp_dir().join(&attempt));
            let dir = &root.0;
            fs::create_dir(dir)?;
            fs::create_dir(dir.join("worker"))?;
            fs::write(dir.join("owner"), &attempt)?;
            let file = dir.join("worker/layout.json");
            fs::write(&file, BEFORE)?;
            let spare = dir.join("副本");
            let mut count = 0;
            let result = apply(dir, &attempt, "w", || {
                count += 1;
                match (count, case) {
                    (2, "替换") => {
                        fs::rename(&file, &spare)?;
                        fs::write(&file, BEFORE)?;
                    }
                    (2, "符号链接") => {
                        fs::rename(&file, &spare)?;
                        symlink(&spare, &file)?;
                    }
                    (2, "硬链接") => fs::hard_link(&file, &spare)?,
                    (2, "换写者") => fs::write(dir.join("managed-writer"), "other")?,
                    (2, "替换归属") => {
                        fs::rename(dir.join("owner"), &spare)?;
                        fs::write(dir.join("owner"), &attempt)?;
                    }
                    (2, "撤权" | "暂停") | (3, "到期") => return Err("许可失效".into()),
                    (3, "篡改") => fs::write(&file, "外部修改")?,
                    _ => {}
                }
                Ok(())
            });
            assert!(result.is_err(), "{case}");
            assert_eq!(
                fs::read_to_string(&file)?,
                match case {
                    "到期" => AFTER,
                    "篡改" => "外部修改",
                    _ => BEFORE,
                }
            );
            assert!(apply(dir, &attempt, "w", || Ok(())).is_err());
        }
        Ok(())
    }
}

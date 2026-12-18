use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::official::Source;

pub const OFFICIAL_REL: &str = ".iCheck/official/official_hash.json";
pub const ANCHOR_HASH_REL: &str = ".iCheck/anchor/anchor_hash.json";
pub const ANCHOR_INDEX_REL: &str = ".iCheck/anchor/anchor_index.json";

pub fn official_path(root: &Path) -> PathBuf {
    root.join(OFFICIAL_REL)
}

pub fn hash_path(root: &Path) -> PathBuf {
    root.join(ANCHOR_HASH_REL)
}

pub fn index_path(root: &Path) -> PathBuf {
    root.join(ANCHOR_INDEX_REL)
}

/// 状态目录必须是真实目录
///
/// `.iCheck` 一旦是符号链接, 读取会落到链接目标上, 写入更是会穿过链接把状态文件
/// 落进任意目录; 所以每个可能已存在的状态目录都要先看 `symlink_metadata`, 它是唯一
/// 不跟随符号链接的检查方式. 不存在是正常的 (首次 check 会新建), 其余情况必须拒绝
pub fn ensure_state_dirs(root: &Path) -> Result<()> {
    for rel in [".iCheck", ".iCheck/official", ".iCheck/anchor"] {
        let path = root.join(rel);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(Error::Data(format!(
                    "{} is a symlink; symlinked state directories are refused \
                     (bind mount the directory instead)",
                    path.display()
                )));
            }
            Ok(meta) if !meta.is_dir() => {
                return Err(Error::Data(format!(
                    "{} exists but is not a directory; the state directory must be a real directory",
                    path.display()
                )));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AnchorFile {
    pub name: String,
    pub size: u64,
    pub blake3: String,
}

/// anchor_hash.json, 覆盖本地目录的全部文件, 不存上游字段
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AnchorHash {
    pub tool: String,
    pub computed_at: String,
    pub files: Vec<AnchorFile>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Summary {
    pub total_files: usize,
    pub official_files: usize,
    pub blake3_files: usize,
}

/// anchor_index.json, 只有模型信息与配置, 不记录任何哈希值
/// 没有 files[], 文件清单的唯一归属是 anchor_hash
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct AnchorIndex {
    pub tool: String,
    pub created_at: String,
    pub updated_at: String,
    pub official_hash: String,
    pub anchor_hash: String,
    pub excluded: Vec<String>,
    pub source: Source,
    pub summary: Summary,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("icheck-anchor-{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 不存在的状态目录留给首次写入去建, 真实目录放行
    #[test]
    fn accepts_missing_or_real_state_directories() {
        let root = scratch("state-ok");
        ensure_state_dirs(&root).unwrap();

        fs::create_dir_all(root.join(".iCheck/official")).unwrap();
        fs::create_dir_all(root.join(".iCheck/anchor")).unwrap();
        ensure_state_dirs(&root).unwrap();
    }

    /// 三层目录任意一层是符号链接都必须拒绝, 错误里点名那一层
    #[cfg(unix)]
    #[test]
    fn rejects_each_symlinked_state_component() {
        for (i, rel) in [".iCheck", ".iCheck/official", ".iCheck/anchor"]
            .into_iter()
            .enumerate()
        {
            let root = scratch(&format!("state-link-{i}"));
            let target = root.join("outside");
            fs::create_dir_all(&target).unwrap();

            let link = root.join(rel);
            if let Some(parent) = link.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            std::os::unix::fs::symlink(&target, &link).unwrap();

            let err = ensure_state_dirs(&root).unwrap_err();
            let msg = format!("{err}");
            assert!(
                msg.contains(&link.display().to_string()),
                "missing path:\n{msg}"
            );
            assert!(
                msg.contains("symlinked state directories are refused"),
                "missing refusal:\n{msg}"
            );
        }
    }
}

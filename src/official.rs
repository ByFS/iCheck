use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::upstream::{Entry, Manifest, Platform};

/// files[].check 的取值
/// pending 是唯一未判定的状态; 其余都是终态
/// "文件已校验完成" 定义为: 不存在 pending 条目
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum CheckState {
    /// 上游哈希已获取, 本地尚未校验
    Pending,
    /// 本地 SHA-256 与上游一致
    Pass,
    /// 本地大小或 SHA-256 与上游不一致
    Fail,
    /// 上游清单里有, 本地目录中不存在
    Missing,
    /// 本地存在但读不了(权限 / IO 错误 / 不是普通文件)
    Unreadable,
}

impl CheckState {
    pub fn is_terminal(self) -> bool {
        !matches!(self, CheckState::Pending)
    }

    /// 结果块里用的标签
    pub fn tag(self) -> &'static str {
        match self {
            CheckState::Pass => crate::report::PASS,
            CheckState::Fail => crate::report::FAIL,
            CheckState::Missing => crate::report::MISSING,
            CheckState::Unreadable => crate::report::UNREADABLE,
            CheckState::Pending => "[PENDING]",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Source {
    pub platform: String,
    pub model_id: String,
    pub url: String,
    /// 抓取时上游仓库 HEAD 的 commit; 只有平台提供时才写 (HF 有, ModelScope 无)
    /// 旧记录缺该字段时为 None, 不影响加载; 缺省时不落盘 null, 记录里不出现该字段
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// 抓取时调用方钉的 revision (分支或 commit); 未指定时不落盘
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
    pub revision: String,
    pub sha256: String,
    pub check: CheckState,
}

/// 记录层里的未覆盖条目: 上游没给内容哈希, 用 blob 指纹做变更检测
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
pub struct UncoveredRecord {
    pub path: String,
    pub size: u64,
    /// git blob 的 SHA-1; 上游不给时缺省不写 (记录里不出现 null)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct OfficialHash {
    pub tool: String,
    pub fetched_at: String,
    pub source: Source,
    /// 建立基线时生效的自定义排除清单, 一致性检查据此比对
    /// 旧记录缺该字段时为空列表
    #[serde(default)]
    pub excludes: Vec<String>,
    /// 上游未覆盖条目的指纹; 旧记录没有该字段, 读作 None (未覆盖 diff 跳过)
    /// 新记录总是 Some, 可能是空数组
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uncovered: Option<Vec<UncoveredRecord>>,
    pub files: Vec<FileEntry>,
}

/// 落盘位置: <模型目录>/.iCheck/official/official_hash.json
pub fn path_in(root: &Path) -> PathBuf {
    root.join(crate::anchor::OFFICIAL_REL)
}

impl OfficialHash {
    /// 从上游清单新建, 全部条目为 pending按 name 字节序排序, 保证输出与并发无关
    /// excludes 是建基线时生效的自定义排除清单, 原样落盘供续跑一致性检查
    /// commit/revision 取自 manifest; entries 与 uncovered 由调用方按同一份排除清单
    /// 过滤后传入 —— 过滤只发生在一处, 记录的 files 与 uncovered 同源
    pub fn new(
        platform: Platform,
        model_id: &str,
        manifest: &Manifest,
        entries: &[Entry],
        mut uncovered: Vec<UncoveredRecord>,
        excludes: Vec<String>,
    ) -> Self {
        let mut files: Vec<FileEntry> = entries
            .iter()
            .map(|e| FileEntry {
                name: e.name.clone(),
                size: e.size,
                revision: e.revision.clone(),
                sha256: e.sha256.clone(),
                check: CheckState::Pending,
            })
            .collect();
        files.sort_by(|a, b| a.name.as_bytes().cmp(b.name.as_bytes()));
        // 与 files 同理: 同一快照的落盘字节稳定, 未覆盖指纹也按 path 排
        uncovered.sort_by(|a, b| a.path.as_bytes().cmp(b.path.as_bytes()));

        OfficialHash {
            tool: crate::TOOL.to_string(),
            fetched_at: crate::now_rfc3339(),
            source: Source {
                platform: platform.as_str().to_string(),
                model_id: model_id.to_string(),
                url: platform.page_url(model_id),
                commit: manifest.commit.clone(),
                revision: manifest.revision.clone(),
            },
            excludes,
            uncovered: Some(uncovered),
            files,
        }
    }

    pub fn is_complete(&self) -> bool {
        self.files.iter().all(|f| f.check.is_terminal())
    }

    pub fn count(&self, s: CheckState) -> usize {
        self.files.iter().filter(|f| f.check == s).count()
    }
}

/// 记录里的基线与当前上游清单的差异: 只做数据, 不决定怎么呈现
///
/// 各列表按 path 字节序, 方便直接打印; 未覆盖指纹只对带指纹的新记录计算
///
/// 本 issue 只落数据层, 由后续 issue 接入 check 的输出; 在接入前二进制里没有
/// 调用方, 因此显式 allow 死代码, 而不是硬塞一个看不见用途的调用点
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct UpstreamDiff {
    pub commit_old: Option<String>,
    pub commit_new: Option<String>,
    /// files[] 的增/删/改 (改 = 同 path 不同 sha256)
    pub tracked_added: Vec<String>,
    pub tracked_removed: Vec<String>,
    pub tracked_changed: Vec<String>,
    /// uncovered[] 的增/删/改 (改 = 同 path 不同 blob)
    pub uncovered_added: Vec<String>,
    pub uncovered_removed: Vec<String>,
    pub uncovered_changed: Vec<String>,
}

/// 计算记录与当前上游清单的差异
///
/// prev.uncovered 为 None 的旧记录跳过未覆盖 diff: 旧记录里没有这些指纹,
/// 全报 added 会把每份旧记录都刷成"上游新增了一堆未覆盖文件"
///
/// 与 UpstreamDiff 同理, 接入 check 输出前没有调用方
#[allow(dead_code)]
pub fn diff_upstream(prev: &OfficialHash, cur: &Manifest) -> UpstreamDiff {
    let old_tracked: BTreeMap<&str, &str> = prev
        .files
        .iter()
        .map(|f| (f.name.as_str(), f.sha256.as_str()))
        .collect();
    let new_tracked: BTreeMap<&str, &str> = cur
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.sha256.as_str()))
        .collect();

    let mut tracked_added = Vec::new();
    let mut tracked_changed = Vec::new();
    for (name, sha) in &new_tracked {
        match old_tracked.get(*name) {
            None => tracked_added.push(name.to_string()),
            Some(old) if *old != *sha => tracked_changed.push(name.to_string()),
            Some(_) => {}
        }
    }
    let tracked_removed: Vec<String> = old_tracked
        .keys()
        .filter(|name| !new_tracked.contains_key(*name))
        .map(|name| name.to_string())
        .collect();

    let mut uncovered_added = Vec::new();
    let mut uncovered_removed = Vec::new();
    let mut uncovered_changed = Vec::new();
    if let Some(old_uncovered) = &prev.uncovered {
        let old: BTreeMap<&str, Option<&str>> = old_uncovered
            .iter()
            .map(|u| (u.path.as_str(), u.blob.as_deref()))
            .collect();
        let new: BTreeMap<&str, Option<&str>> = cur
            .uncovered
            .iter()
            .map(|u| (u.path.as_str(), u.blob.as_deref()))
            .collect();
        for (path, blob) in &new {
            match old.get(*path) {
                None => uncovered_added.push(path.to_string()),
                Some(old_blob) if *old_blob != *blob => uncovered_changed.push(path.to_string()),
                Some(_) => {}
            }
        }
        uncovered_removed = old
            .keys()
            .filter(|path| !new.contains_key(*path))
            .map(|path| path.to_string())
            .collect();
    }

    UpstreamDiff {
        commit_old: prev.source.commit.clone(),
        commit_new: cur.commit.clone(),
        tracked_added,
        tracked_removed,
        tracked_changed,
        uncovered_added,
        uncovered_removed,
        uncovered_changed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::upstream::{Entry, Manifest, Uncovered};

    fn source() -> Source {
        Source {
            platform: "huggingface".to_string(),
            model_id: "demo/tiny".to_string(),
            url: "https://huggingface.co/demo/tiny".to_string(),
            commit: None,
            revision: None,
        }
    }

    fn record(
        commit: Option<&str>,
        tracked: &[(&str, &str)],
        uncovered: Option<&[(&str, u64, Option<&str>)]>,
    ) -> OfficialHash {
        OfficialHash {
            tool: "icheck test".to_string(),
            fetched_at: "2026-12-18T00:00:00+08:00".to_string(),
            source: Source {
                commit: commit.map(str::to_string),
                ..source()
            },
            excludes: Vec::new(),
            uncovered: uncovered.map(|list| {
                list.iter()
                    .map(|(path, size, blob)| UncoveredRecord {
                        path: path.to_string(),
                        size: *size,
                        blob: blob.map(str::to_string),
                    })
                    .collect()
            }),
            files: tracked
                .iter()
                .map(|(name, sha)| FileEntry {
                    name: name.to_string(),
                    size: 1,
                    revision: String::new(),
                    sha256: sha.to_string(),
                    check: CheckState::Pass,
                })
                .collect(),
        }
    }

    fn manifest(
        commit: Option<&str>,
        tracked: &[(&str, &str)],
        uncovered: &[(&str, u64, Option<&str>)],
    ) -> Manifest {
        Manifest {
            commit: commit.map(str::to_string),
            revision: None,
            entries: tracked
                .iter()
                .map(|(name, sha)| Entry {
                    name: name.to_string(),
                    size: 1,
                    revision: String::new(),
                    sha256: sha.to_string(),
                })
                .collect(),
            uncovered: uncovered
                .iter()
                .map(|(path, size, blob)| Uncovered {
                    path: path.to_string(),
                    size: *size,
                    blob: blob.map(str::to_string),
                })
                .collect(),
        }
    }

    /// 旧记录没有 revision/uncovered 字段, 读作 None, 不影响加载
    #[test]
    fn an_old_record_loads_without_the_new_fields() {
        let text = r#"{
            "tool": "icheck 0.6.0",
            "fetched_at": "2026-12-01T00:00:00+08:00",
            "source": {"platform": "modelscope", "model_id": "demo/tiny", "url": "u"},
            "excludes": [],
            "files": []
        }"#;
        let oh: OfficialHash = serde_json::from_str(text).unwrap();
        assert_eq!(oh.source.revision, None);
        assert_eq!(oh.source.commit, None);
        assert_eq!(oh.uncovered, None);
    }

    /// 新记录: Source 的 commit/revision 缺失不落盘; uncovered 总是写出, 空数组也写出
    #[test]
    fn new_fields_are_written_only_when_present() {
        let oh = record(None, &[("a.bin", "aa")], Some(&[]));
        let text = serde_json::to_string(&oh).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        // files[].revision 是逐文件字段, 一直有; Source 上的 revision/commit 才该缺省
        assert!(v["source"].get("revision").is_none(), "{text}");
        assert!(v["source"].get("commit").is_none(), "{text}");
        assert_eq!(v["uncovered"], serde_json::json!([]), "{text}");

        let back: OfficialHash = serde_json::from_str(&text).unwrap();
        assert_eq!(back.uncovered, Some(Vec::new()));
    }

    /// 未覆盖指纹的 blob 缺失时不落盘 null
    #[test]
    fn an_uncovered_record_without_a_blob_writes_no_null() {
        let oh = record(None, &[], Some(&[("README.md", 10, None)]));
        let text = serde_json::to_string(&oh).unwrap();
        assert!(!text.contains("null"), "{text}");
        let back: OfficialHash = serde_json::from_str(&text).unwrap();
        let u = back.uncovered.unwrap();
        assert_eq!(u.len(), 1);
        assert_eq!(u[0].path, "README.md");
        assert_eq!(u[0].size, 10);
        assert_eq!(u[0].blob, None);
    }

    /// new() 把 manifest 的 commit/revision 写进 Source, 未覆盖指纹按 path 排序
    #[test]
    fn new_records_the_manifest_fingerprints() {
        let m = Manifest {
            commit: Some("abc".to_string()),
            revision: Some("v1".to_string()),
            entries: vec![Entry {
                name: "b.bin".to_string(),
                size: 1,
                revision: String::new(),
                sha256: "bb".to_string(),
            }],
            uncovered: Vec::new(),
        };
        let oh = OfficialHash::new(
            Platform::HuggingFace,
            "demo/tiny",
            &m,
            &m.entries,
            vec![
                UncoveredRecord {
                    path: "z.md".to_string(),
                    size: 3,
                    blob: Some("33".to_string()),
                },
                UncoveredRecord {
                    path: "a.md".to_string(),
                    size: 1,
                    blob: None,
                },
            ],
            Vec::new(),
        );
        assert_eq!(oh.source.commit.as_deref(), Some("abc"));
        assert_eq!(oh.source.revision.as_deref(), Some("v1"));
        let u = oh.uncovered.expect("new records always carry uncovered");
        let paths: Vec<&str> = u.iter().map(|u| u.path.as_str()).collect();
        assert_eq!(paths, ["a.md", "z.md"]);
    }

    /// tracked 差异: 按 path 的增/删/改 (改 = 同 path 不同 sha256), 输出按 path 排序
    #[test]
    fn diff_reports_tracked_movement() {
        let prev = record(
            Some("aaaa"),
            &[("gone.bin", "11"), ("same.bin", "22"), ("edit.bin", "33")],
            Some(&[]),
        );
        let cur = manifest(
            Some("bbbb"),
            &[("new.bin", "44"), ("same.bin", "22"), ("edit.bin", "35")],
            &[],
        );
        let d = diff_upstream(&prev, &cur);
        assert_eq!(d.commit_old.as_deref(), Some("aaaa"));
        assert_eq!(d.commit_new.as_deref(), Some("bbbb"));
        assert_eq!(d.tracked_added, ["new.bin"]);
        assert_eq!(d.tracked_removed, ["gone.bin"]);
        assert_eq!(d.tracked_changed, ["edit.bin"]);
    }

    /// 未覆盖差异: 改 = 同 path 不同 blob
    #[test]
    fn diff_reports_uncovered_movement_by_blob() {
        let prev = record(
            None,
            &[],
            Some(&[
                ("edit.md", 1, Some("cc")),
                ("gone.md", 1, Some("bb")),
                ("keep.md", 1, Some("aa")),
                ("same-none.md", 1, None),
            ]),
        );
        let cur = manifest(
            None,
            &[],
            &[
                ("edit.md", 1, Some("dd")),
                ("keep.md", 1, Some("aa")),
                ("new.md", 1, None),
                ("same-none.md", 1, None),
            ],
        );
        let d = diff_upstream(&prev, &cur);
        assert_eq!(d.uncovered_added, ["new.md"]);
        assert_eq!(d.uncovered_removed, ["gone.md"]);
        assert_eq!(d.uncovered_changed, ["edit.md"]);
    }

    /// 旧记录没有未覆盖指纹 (None): 未覆盖 diff 三组都留空, 不把旧文件全报成新增
    #[test]
    fn diff_skips_uncovered_for_old_records() {
        let prev = record(None, &[], None);
        let cur = manifest(None, &[], &[("x.md", 1, Some("aa"))]);
        let d = diff_upstream(&prev, &cur);
        assert!(d.uncovered_added.is_empty());
        assert!(d.uncovered_removed.is_empty());
        assert!(d.uncovered_changed.is_empty());
    }

    /// blob 从无到有也算变更
    #[test]
    fn diff_treats_a_new_blob_as_a_change() {
        let prev = record(None, &[], Some(&[("x.md", 1, None)]));
        let cur = manifest(None, &[], &[("x.md", 1, Some("aa"))]);
        assert_eq!(diff_upstream(&prev, &cur).uncovered_changed, ["x.md"]);
    }
}

//! 上游移动的呈现层: 状态映射, check 的警告行, `--upstream-only` 的报告
//!
//! 差异计算在 `official::diff_upstream` 的数据层, 这里只做三件事:
//! - `status_of` 把差异映射成 Unchanged / Changed / Baseline
//! - `warn_lines` 产 check 里的一行摘要加最多 10 个名字
//! - `render_report` 产 `--upstream-only` 的逐模型文本 (纯函数, 逐字节可测)
//!
//! 输出全 ASCII: 报告要能直接贴进工单和 CI 日志.

use std::fmt::Write as _;
use std::path::Path;

use crate::official::{OfficialHash, UpstreamDiff};

/// `--upstream-only` 的结论, 与退出码一一对应
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum UpstreamStatus {
    /// 有记录且无移动
    Unchanged,
    /// 有记录且 detect 到移动
    Changed,
    /// 没有旧记录: 本次就是基线
    Baseline,
    /// 抓取或解析失败
    Error,
}

impl UpstreamStatus {
    pub fn label(self) -> &'static str {
        match self {
            UpstreamStatus::Unchanged => "UNCHANGED",
            UpstreamStatus::Changed => "CHANGED",
            UpstreamStatus::Baseline => "BASELINE",
            UpstreamStatus::Error => "ERROR",
        }
    }

    /// 退出码: 0 = 无移动或基线, 1 = 有移动, 3 = 错误
    pub fn exit_code(self) -> u8 {
        match self {
            UpstreamStatus::Unchanged | UpstreamStatus::Baseline => 0,
            UpstreamStatus::Changed => 1,
            UpstreamStatus::Error => 3,
        }
    }
}

/// commit 只展示前 8 位, 日志与报告行不为此变长
pub fn short_commit(commit: &str) -> &str {
    let end = commit
        .char_indices()
        .nth(8)
        .map_or(commit.len(), |(i, _)| i);
    &commit[..end]
}

/// 有记录时按差异判定; 旧记录 (无 commit) 也按 tracked diff 定, 不标 Baseline
///
/// Baseline 只留给 prev 完全不存在的情况
pub fn status_of(prev: Option<&OfficialHash>, diff: Option<&UpstreamDiff>) -> UpstreamStatus {
    let (Some(p), Some(d)) = (prev, diff) else {
        return UpstreamStatus::Baseline;
    };
    let changed = has_changes(d);
    // commit 移动本身就是上游移动; 旧记录没有旧 commit, 只能靠 tracked diff
    let commit_moved = matches!(
        (p.source.commit.as_deref(), d.commit_new.as_deref()),
        (Some(old), Some(new)) if old != new
    );
    if changed || commit_moved {
        UpstreamStatus::Changed
    } else {
        UpstreamStatus::Unchanged
    }
}

/// 差异里是否有任何一条 (tracked 或 uncovered)
pub fn has_changes(d: &UpstreamDiff) -> bool {
    !d.tracked_added.is_empty()
        || !d.tracked_removed.is_empty()
        || !d.tracked_changed.is_empty()
        || !d.uncovered_added.is_empty()
        || !d.uncovered_removed.is_empty()
        || !d.uncovered_changed.is_empty()
}

/// check 里的移动警告: 摘要一行 + 最多 10 个名字 + 溢出指针
///
/// 名字顺序 changed -> added -> removed, tracked 先于 uncovered;
/// 摘要与 `--upstream-only` 的计数口径一致, 全 ASCII
pub fn warn_lines(model_id: &str, d: &UpstreamDiff) -> Vec<String> {
    let mut lines = Vec::new();
    lines.push(format!(
        "upstream moved: {model_id}: commit {} -> {}, tracked {} changed, {} added, {} removed, uncovered {} changed",
        short(d.commit_old.as_deref()),
        short(d.commit_new.as_deref()),
        d.tracked_changed.len(),
        d.tracked_added.len(),
        d.tracked_removed.len(),
        d.uncovered_changed.len(),
    ));

    let names = change_names(d);
    for (kind, name) in names.iter().take(NAME_LIMIT) {
        lines.push(format!("  {kind:<8}{name}"));
    }
    if names.len() > NAME_LIMIT {
        lines.push(format!(
            "  ... and {} more (run --upstream-only for the full list)",
            names.len() - NAME_LIMIT
        ));
    }
    lines
}

/// 警告里最多逐行列出的名字数
const NAME_LIMIT: usize = 10;

/// 差异条目的展示顺序: changed -> added -> removed, tracked 先于 uncovered
fn change_names(d: &UpstreamDiff) -> Vec<(&'static str, &str)> {
    let mut names: Vec<(&'static str, &str)> = Vec::new();
    for n in &d.tracked_changed {
        names.push(("changed", n));
    }
    for n in &d.tracked_added {
        names.push(("added", n));
    }
    for n in &d.tracked_removed {
        names.push(("removed", n));
    }
    for n in &d.uncovered_changed {
        names.push(("changed", n));
    }
    for n in &d.uncovered_added {
        names.push(("added", n));
    }
    for n in &d.uncovered_removed {
        names.push(("removed", n));
    }
    names
}

fn short(commit: Option<&str>) -> &str {
    commit.map(short_commit).unwrap_or("?")
}

/// `--upstream-only` 单个模型的报告内容
pub struct Report<'a> {
    /// 批量模式的模型路径行; 单模型为 None
    pub path: Option<&'a Path>,
    pub model_id: &'a str,
    /// 记录里的旧 commit; 旧记录可能没有
    pub commit_old: Option<&'a str>,
    pub commit_new: Option<&'a str>,
    /// 有记录时的差异; BASELINE 为 None
    pub diff: Option<&'a UpstreamDiff>,
    /// 旧记录没有 uncovered 指纹: 未覆盖段不计算
    pub legacy_uncovered: bool,
    /// BASELINE 的清单总量
    pub tracked_total: usize,
    pub uncovered_total: usize,
    pub status: UpstreamStatus,
}

/// 渲染 `--upstream-only` 的逐模型报告 (全 ASCII, 结尾带换行)
pub fn render_report(r: &Report<'_>) -> String {
    let mut out = String::new();
    if let Some(p) = r.path {
        let _ = writeln!(out, "Model: {}", p.display());
    }
    let _ = writeln!(out, "Upstream: {}", r.model_id);

    // Commit 行: 有移动时给范围, 其余给当前值; 旧记录注明没有旧 commit
    let commit = match (r.commit_old, r.commit_new) {
        (Some(old), Some(new)) if old != new => {
            format!("{} -> {}", short_commit(old), short_commit(new))
        }
        (None, Some(new)) if r.status != UpstreamStatus::Baseline => {
            format!("{} (record has no commit)", short_commit(new))
        }
        (_, Some(new)) => short_commit(new).to_string(),
        (_, None) => "unknown".to_string(),
    };
    let _ = writeln!(out, "{:<9} {}", "Commit:", commit);

    match r.status {
        UpstreamStatus::Baseline => {
            let _ = writeln!(
                out,
                "{:<9} {}",
                "Tracked:",
                crate::report::files(r.tracked_total)
            );
            let _ = writeln!(
                out,
                "{:<9} {}",
                "Uncovered:",
                crate::report::files(r.uncovered_total)
            );
        }
        _ => {
            let d = r.diff.expect("non-baseline report carries a diff");
            let _ = writeln!(out, "{:<9} {}", "Tracked:", diff_summary(d, true));
            push_names(&mut out, d, true);
            if r.legacy_uncovered {
                let _ = writeln!(out, "{:<9} not recorded", "Uncovered:");
            } else {
                let _ = writeln!(out, "{:<9} {}", "Uncovered:", diff_summary(d, false));
                push_names(&mut out, d, false);
            }
        }
    }

    let _ = writeln!(out, "{:<9} {}", "Status:", r.status.label());
    out
}

/// 抓取失败时的报告块: 只有来源与结论, 错误正文走 stderr
pub fn render_error(path: Option<&Path>, label: &str) -> String {
    let mut out = String::new();
    if let Some(p) = path {
        let _ = writeln!(out, "Model: {}", p.display());
    }
    let _ = writeln!(out, "Upstream: {label}");
    let _ = writeln!(out, "{:<9} {}", "Status:", UpstreamStatus::Error.label());
    out
}

/// "N changed, N added, N removed"
fn diff_summary(d: &UpstreamDiff, tracked: bool) -> String {
    let (changed, added, removed) = if tracked {
        (&d.tracked_changed, &d.tracked_added, &d.tracked_removed)
    } else {
        (
            &d.uncovered_changed,
            &d.uncovered_added,
            &d.uncovered_removed,
        )
    };
    format!(
        "{} changed, {} added, {} removed",
        changed.len(),
        added.len(),
        removed.len()
    )
}

/// 报告里的完整清单: changed -> added -> removed, 不设上限
fn push_names(out: &mut String, d: &UpstreamDiff, tracked: bool) {
    let names: Vec<(&'static str, &str)> = if tracked {
        let mut v = Vec::new();
        for n in &d.tracked_changed {
            v.push(("changed", n.as_str()));
        }
        for n in &d.tracked_added {
            v.push(("added", n.as_str()));
        }
        for n in &d.tracked_removed {
            v.push(("removed", n.as_str()));
        }
        v
    } else {
        let mut v = Vec::new();
        for n in &d.uncovered_changed {
            v.push(("changed", n.as_str()));
        }
        for n in &d.uncovered_added {
            v.push(("added", n.as_str()));
        }
        for n in &d.uncovered_removed {
            v.push(("removed", n.as_str()));
        }
        v
    };
    for (kind, name) in names {
        let _ = writeln!(out, "  {kind:<8}{name}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::official::{Source, UncoveredRecord};
    use std::path::PathBuf;

    fn record(commit: Option<&str>, files: &[(&str, &str)]) -> OfficialHash {
        OfficialHash {
            tool: "icheck test".to_string(),
            fetched_at: "2026-01-01T00:00:00+08:00".to_string(),
            source: Source {
                platform: "huggingface".to_string(),
                model_id: "demo/tiny".to_string(),
                url: "u".to_string(),
                commit: commit.map(str::to_string),
                revision: None,
            },
            excludes: Vec::new(),
            uncovered: Some(Vec::new()),
            files: files
                .iter()
                .map(|(name, sha)| crate::official::FileEntry {
                    name: name.to_string(),
                    size: 1,
                    revision: String::new(),
                    sha256: sha.to_string(),
                    check: crate::official::CheckState::Pass,
                })
                .collect(),
        }
    }

    fn no_changes(commit_old: Option<&str>, commit_new: Option<&str>) -> UpstreamDiff {
        UpstreamDiff {
            commit_old: commit_old.map(str::to_string),
            commit_new: commit_new.map(str::to_string),
            tracked_changed: Vec::new(),
            tracked_added: Vec::new(),
            tracked_removed: Vec::new(),
            uncovered_changed: Vec::new(),
            uncovered_added: Vec::new(),
            uncovered_removed: Vec::new(),
        }
    }

    fn diff() -> UpstreamDiff {
        UpstreamDiff {
            commit_old: Some("aaaaaaaa1111".to_string()),
            commit_new: Some("bbbbbbbb2222".to_string()),
            tracked_changed: vec!["a.bin".to_string()],
            tracked_added: vec!["b.bin".to_string()],
            tracked_removed: Vec::new(),
            uncovered_changed: vec!["README.md".to_string()],
            uncovered_added: Vec::new(),
            uncovered_removed: Vec::new(),
        }
    }

    #[test]
    fn status_maps_baseline_unchanged_changed_and_legacy() {
        let d = diff();
        assert_eq!(status_of(None, None), UpstreamStatus::Baseline);
        // 有记录且 tracked/sha 全同: Unchanged (commit 相同)
        let same = record(Some("aaaaaaaa1111"), &[("a.bin", "s")]);
        let same_diff = no_changes(Some("aaaaaaaa1111"), Some("aaaaaaaa1111"));
        assert_eq!(
            status_of(Some(&same), Some(&same_diff)),
            UpstreamStatus::Unchanged
        );
        // 任一差异: Changed
        assert_eq!(status_of(Some(&same), Some(&d)), UpstreamStatus::Changed);
        // commit 移动但文件全同: Changed
        let moved = no_changes(Some("aaaaaaaa1111"), Some("bbbbbbbb2222"));
        assert_eq!(
            status_of(Some(&same), Some(&moved)),
            UpstreamStatus::Changed
        );
        // 旧记录 (无 commit): 只看 diff, 不标 Baseline
        let legacy = record(None, &[("a.bin", "s")]);
        assert_eq!(
            status_of(Some(&legacy), Some(&same_diff)),
            UpstreamStatus::Unchanged
        );
        assert_eq!(status_of(Some(&legacy), Some(&d)), UpstreamStatus::Changed);
    }

    #[test]
    fn warning_caps_names_at_ten_and_keeps_the_order() {
        let mut many = no_changes(Some("aaaaaaaa1111"), Some("bbbbbbbb2222"));
        many.tracked_changed = (0..7).map(|i| format!("c{i}.bin")).collect();
        many.tracked_added = (0..3).map(|i| format!("a{i}.bin")).collect();
        many.uncovered_changed = (0..4).map(|i| format!("u{i}.md")).collect();
        let lines = warn_lines("demo/tiny", &many);
        // 1 行摘要 + 10 行名字 + 1 行溢出
        assert_eq!(lines.len(), 12, "{lines:?}");
        assert!(lines[0].contains("demo/tiny"), "{lines:?}");
        assert!(
            lines[0].contains("commit aaaaaaaa -> bbbbbbbb"),
            "{lines:?}"
        );
        assert!(
            lines[0].contains("tracked 7 changed, 3 added, 0 removed"),
            "{lines:?}"
        );
        // 前 10 个名字: 7 changed + 3 added; uncovered 被挤到溢出
        assert!(lines[1].starts_with("  changed c0.bin"), "{lines:?}");
        assert!(lines[10].starts_with("  added   a2.bin"), "{lines:?}");
        assert_eq!(
            lines[11],
            "  ... and 4 more (run --upstream-only for the full list)"
        );
    }

    #[test]
    fn report_renders_changed_unchanged_baseline_and_error() {
        let d = diff();
        let changed = render_report(&Report {
            path: None,
            model_id: "demo/tiny",
            commit_old: Some("aaaaaaaa1111"),
            commit_new: Some("bbbbbbbb2222"),
            diff: Some(&d),
            legacy_uncovered: false,
            tracked_total: 2,
            uncovered_total: 1,
            status: UpstreamStatus::Changed,
        });
        assert_eq!(
            changed,
            "Upstream: demo/tiny\n\
             Commit:   aaaaaaaa -> bbbbbbbb\n\
             Tracked:  1 changed, 1 added, 0 removed\n\
             \x20 changed a.bin\n\
             \x20 added   b.bin\n\
             Uncovered: 1 changed, 0 added, 0 removed\n\
             \x20 changed README.md\n\
             Status:   CHANGED\n"
        );

        let clean = no_changes(Some("aaaaaaaa1111"), Some("aaaaaaaa1111"));
        let unchanged = render_report(&Report {
            path: None,
            model_id: "demo/tiny",
            commit_old: Some("aaaaaaaa1111"),
            commit_new: Some("aaaaaaaa1111"),
            diff: Some(&clean),
            legacy_uncovered: false,
            tracked_total: 2,
            uncovered_total: 1,
            status: UpstreamStatus::Unchanged,
        });
        assert_eq!(
            unchanged,
            "Upstream: demo/tiny\n\
             Commit:   aaaaaaaa\n\
             Tracked:  0 changed, 0 added, 0 removed\n\
             Uncovered: 0 changed, 0 added, 0 removed\n\
             Status:   UNCHANGED\n"
        );

        let baseline = render_report(&Report {
            path: Some(&PathBuf::from("/models/x")),
            model_id: "demo/tiny",
            commit_old: None,
            commit_new: Some("bbbbbbbb2222"),
            diff: None,
            legacy_uncovered: false,
            tracked_total: 1,
            uncovered_total: 2,
            status: UpstreamStatus::Baseline,
        });
        assert_eq!(
            baseline,
            "Model: /models/x\n\
             Upstream: demo/tiny\n\
             Commit:   bbbbbbbb\n\
             Tracked:  1 file\n\
             Uncovered: 2 files\n\
             Status:   BASELINE\n"
        );

        assert_eq!(
            render_error(None, "demo/tiny"),
            "Upstream: demo/tiny\nStatus:   ERROR\n"
        );

        assert_eq!(UpstreamStatus::Unchanged.exit_code(), 0);
        assert_eq!(UpstreamStatus::Baseline.exit_code(), 0);
        assert_eq!(UpstreamStatus::Changed.exit_code(), 1);
        assert_eq!(UpstreamStatus::Error.exit_code(), 3);
    }

    #[test]
    fn legacy_report_notes_the_missing_record_commit() {
        let d = no_changes(None, Some("bbbbbbbb2222"));
        let out = render_report(&Report {
            path: None,
            model_id: "demo/tiny",
            commit_old: None,
            commit_new: Some("bbbbbbbb2222"),
            diff: Some(&d),
            legacy_uncovered: true,
            tracked_total: 1,
            uncovered_total: 0,
            status: UpstreamStatus::Unchanged,
        });
        assert!(out.contains("bbbbbbbb (record has no commit)"), "{out}");
        assert!(out.contains("Uncovered: not recorded"), "{out}");
        // UncoveredRecord 的结构不参与渲染, 只确认类型仍在作用域
        let _ = UncoveredRecord {
            path: "x".to_string(),
            size: 0,
            blob: None,
        };
    }
}

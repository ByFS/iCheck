use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::anchor;
use crate::error::{Error, Result};
use crate::exclude;
use crate::gate::{self, Gate, Governor};
use crate::hashing::{self, Algorithm};
use crate::jsonio;
use crate::official::{self, CheckState, FileEntry, OfficialHash};
use crate::report::{self, Row};
use crate::upstream::{self, Manifest, Platform};

const POLL: Duration = Duration::from_millis(200);

pub struct Outcome {
    /// 非 pass 的条目数, 决定退出码: 缺失也计在这里, 与报告里的 Failed 不是一回事
    pub non_pass: usize,
    /// 其中"内容哈希不符"的条数, 用于与"仅集合级差异"区分退出码
    pub hash_mismatch: usize,
    /// 状态行用的计数与耗时: pass/total 与墙钟 (守卫拒绝时 0/0/0s)
    pub files_pass: usize,
    pub files_total: usize,
    /// 其中缺失的条数: 状态行的结论按它区分 WARNING 与 FAIL
    pub missing: usize,
    /// 上游没给哈希的条数: 状态行给出覆盖范围
    pub uncovered: usize,
    pub elapsed: std::time::Duration,
}

struct Task {
    idx: usize,
    path: PathBuf,
    size: u64,
    sha256: String,
}

/// 单个文件的判定结果
struct Verdict {
    state: CheckState,
    /// 只在非 pass 时给, 逐行展开在结果块里的文件行下面
    detail: Vec<String>,
    /// 这次失败是"内容哈希不符"而不是"大小不符 / 读不了"
    hash_mismatch: bool,
}

impl Verdict {
    fn plain(state: CheckState) -> Self {
        Verdict {
            state,
            detail: Vec::new(),
            hash_mismatch: false,
        }
    }

    fn with_detail(state: CheckState, detail: Vec<String>) -> Self {
        Verdict {
            state,
            detail,
            hash_mismatch: false,
        }
    }

    fn mismatch(detail: Vec<String>) -> Self {
        Verdict {
            state: CheckState::Fail,
            detail,
            hash_mismatch: true,
        }
    }
}

pub fn run(
    root: &Path,
    platform: Platform,
    model_id: &str,
    revision: Option<&str>,
    force: bool,
) -> Result<Outcome> {
    anchor::ensure_state_dirs(root)?;
    let state_path = official::path_in(root);
    let started = Instant::now();

    crate::info!("Model ID: {model_id}");

    let prev: Option<OfficialHash> = jsonio::load(&state_path)?;
    crate::debug!(
        "state {}: {}",
        state_path.display(),
        match &prev {
            None => "absent, fresh run".to_string(),
            Some(p) => format!(
                "present, {} entries, complete={}",
                p.files.len(),
                p.is_complete()
            ),
        }
    );

    // 自定义排除清单: 与上次建基线用的必须一致, 否则基线口径变了, 续跑没有意义
    // 放在 fetch 之前, 被拒绝时不触网; -f 从零重建基线, 新清单天然适用, 不挡
    let excludes = exclude::load(root)?;
    if let Some(p) = &prev
        && p.excludes != excludes
        && !force
    {
        return Err(Error::Upstream(format!(
            "the exclude list changed since {} was built; \
             restore .iCheck/exclude, re-run with -f/--force, or delete the record",
            state_path.display()
        )));
    }

    // 上次已跑完时不再静默全量重验: 先提示退出, -f/--force 才真正重来,
    // 否则一次误跑就是整个模型的重读重算
    if let Some(p) = &prev
        && p.is_complete()
        && !force
    {
        return Err(Error::Usage(
            "the previous check completed; re-running would re-hash every file, \
             pass -f/--force to force it (with --revision to pin an older snapshot), \
             or delete official_hash.json and start over"
                .to_string(),
        ));
    }

    crate::info!("Fetching upstream manifest");

    let fetch_started = Instant::now();
    let manifest = upstream::fetch(platform, model_id, revision)?;
    crate::debug!("fetch finished in {} ms", fetch_started.elapsed().as_millis());

    // 总数含未覆盖条目: 先给"上游清单有多大", 未覆盖的哪些文件在后面逐行列出
    crate::info!(
        "Upstream manifest: {}",
        report::files(manifest.entries.len() + manifest.uncovered())
    );

    // 上游移动只给可见性, 不直接改变续跑判定 (判定看逐文件哈希);
    // README/jinja 这类没有内容哈希的条目在 HF 上不入清单, 只有 commit 能暴露它们的更新
    if let Some(p) = &prev
        && let (Some(old), Some(new)) = (p.source.commit.as_deref(), manifest.commit.as_deref())
        && old != new
    {
        crate::warn!(
            "upstream moved: commit {} -> {}",
            short_commit(old),
            short_commit(new)
        );
    }

    // 排除清单命中上游清单的条目不进基线, 也不计 missing;
    // 与"没给哈希"同为口径问题, 数量单独 WARN 让人看见
    let entries: Vec<upstream::Entry> = manifest
        .entries
        .iter()
        .filter(|e| !exclude::is_excluded(&e.name, &excludes))
        .cloned()
        .collect();
    let excluded = manifest.entries.len() - entries.len();
    // 上游没给哈希的文件同样按排除清单过滤: 既不进基线, 也不出现在报告里
    // 一份过滤结果同时供报告 (path 列表) 与记录层 (指纹) 使用
    let uncovered_records: Vec<official::UncoveredRecord> = manifest
        .uncovered
        .iter()
        .filter(|u| !exclude::is_excluded(&u.path, &excludes))
        .map(|u| official::UncoveredRecord {
            path: u.path.clone(),
            size: u.size,
            blob: u.blob.clone(),
        })
        .collect();
    let uncovered: Vec<String> = uncovered_records.iter().map(|u| u.path.clone()).collect();
    if excluded > 0 {
        crate::warn!(
            "{} are excluded by the exclude list, they are not in the baseline",
            report::files(excluded)
        );
    }

    // 续跑只在"上次中断且未加 -f"时成立; -f 无视旧状态, 从头全量重验
    // 跳过已有记录会谎报通过, 所以要么续跑要么全量, 没有第三条路
    let resuming = !force && prev.as_ref().is_some_and(|p| !p.is_complete());
    crate::debug!("resuming: {resuming}");

    let mut state = if resuming {
        let p = prev.as_ref().unwrap();
        // 跨快照不能续跑: 已记录的 pass/fail 属于旧快照, 续下去没有意义
        verify_same_snapshot(p, &manifest)?;
        let mut s = OfficialHash::new(
            platform,
            model_id,
            &manifest,
            &entries,
            uncovered_records,
            excludes.clone(),
        );
        let old: HashMap<&str, CheckState> =
            p.files.iter().map(|f| (f.name.as_str(), f.check)).collect();
        for f in s.files.iter_mut() {
            if let Some(c) = old.get(f.name.as_str()) {
                f.check = *c;
            }
        }
        // 快照没变, 保留首次抓取时间作为溯源地
        s.fetched_at = p.fetched_at.clone();
        s
    } else {
        OfficialHash::new(
            platform,
            model_id,
            &manifest,
            &entries,
            uncovered_records,
            excludes.clone(),
        )
    };

    // 建任务: 续跑时只有 pass 且本地大小仍与记录一致的才跳过, 其余一律重算
    let mut tasks = Vec::new();
    let mut skipped = 0usize;
    for (idx, f) in state.files.iter().enumerate() {
        let local = root.join(&f.name);
        let local_size = std::fs::metadata(&local).ok().map(|m| m.len());
        if f.check == CheckState::Pass && local_size == Some(f.size) {
            skipped += 1;
            continue;
        }
        tasks.push(Task {
            idx,
            path: local,
            size: f.size,
            sha256: f.sha256.clone(),
        });
    }

    let total_bytes: u64 = tasks.iter().map(|t| t.size).sum();
    crate::debug!(
        "{} entries: {skipped} skipped, {} to verify, {:.2} GB expected",
        state.files.len(),
        tasks.len(),
        total_bytes as f64 / 1e9
    );

    crate::log::blank();
    crate::info!("Checking model");
    if skipped > 0 {
        crate::info!("Resume: {skipped} already passed, {} to verify", tasks.len());
    }

    let mut details: HashMap<usize, Vec<String>> = HashMap::new();
    let mut hash_mismatch = 0usize;
    if !tasks.is_empty() {
        hash_mismatch = run_tasks(&mut state, &tasks, total_bytes, &state_path, &mut details)?;
    }

    crate::log::blank();
    let non_pass = report(&state, &details, &state_path, &uncovered);

    Ok(Outcome {
        non_pass,
        hash_mismatch,
        files_pass: state.count(CheckState::Pass),
        files_total: state.files.len(),
        missing: state.count(CheckState::Missing),
        uncovered: uncovered.len(),
        elapsed: started.elapsed(),
    })
}

/// 结果报告, 跳过重算的路径和正常跑完的路径共用
/// 返回非 pass 的条目数, 由调用方决定退出码
fn report(
    state: &OfficialHash,
    details: &HashMap<usize, Vec<String>>,
    state_path: &Path,
    uncovered: &[String],
) -> usize {
    let pass = state.count(CheckState::Pass);
    let total = state.files.len() + uncovered.len();
    let non_pass = state.files.len() - pass;
    let missing = state.count(CheckState::Missing);
    let failed = non_pass - missing;

    // 条目太多时只列非 pass 的, 避免上万个小文件刷屏
    let list_all = total <= report::LIST_LIMIT;
    let mut rows: Vec<Row> = Vec::new();
    for (idx, f) in state.files.iter().enumerate() {
        if !list_all && f.check == CheckState::Pass {
            continue;
        }
        let detail = details.get(&idx).cloned().unwrap_or_default();
        rows.push(Row::with_detail(f.check.tag(), &f.name, detail));
    }
    // 未覆盖条目只报告范围, 不参与判定; 与判定行混排后按名字排序, 读起来是一张清单
    for name in uncovered {
        rows.push(Row::new(report::UNCOVERED, name));
    }
    rows.sort_by(|a, b| a.name.cmp(&b.name));
    let mut shown = report::print_rows(&rows);
    if !list_all {
        println!(
            "{:width$} ... {pass} more not listed",
            "",
            width = report::TAG_WIDTH
        );
        shown += 1;
    }

    if shown > 0 {
        println!();
    }
    let mut pairs = vec![
        ("Files", total.to_string()),
        ("Passed", pass.to_string()),
    ];
    // 缺失单独一行: 它说明集合不完整, 而不是内容损坏
    if missing > 0 {
        pairs.push(("Missing", missing.to_string()));
    }
    if !uncovered.is_empty() {
        pairs.push(("Uncovered", uncovered.len().to_string()));
    }
    pairs.push(("Failed", failed.to_string()));
    pairs.push(("State", state_path.display().to_string()));
    report::print_summary(&pairs, report::result_of(failed, missing, 0));
    non_pass
}

/// commit 只展示前 8 位, 日志行不为此变长
fn short_commit(commit: &str) -> &str {
    let end = commit
        .char_indices()
        .nth(8)
        .map_or(commit.len(), |(i, _)| i);
    &commit[..end]
}

/// 续跑前确认上游快照没变, 按哈希清单比对, 不依赖平台的 revision 语义
fn verify_same_snapshot(prev: &OfficialHash, manifest: &Manifest) -> Result<()> {
    // 新旧 commit 已知且不同时附在错误里: 用户能直接看出上游移动了哪一版到哪一版
    let range = match (prev.source.commit.as_deref(), manifest.commit.as_deref()) {
        (Some(old), Some(new)) if old != new => format!(
            " (commit {} -> {})",
            short_commit(old),
            short_commit(new)
        ),
        _ => String::new(),
    };
    if prev.files.len() != manifest.entries.len() {
        return Err(Error::Upstream(format!(
            "manifest entry count changed from {} to {}{range}, cannot resume; check --revision, or delete official_hash.json and start over",
            prev.files.len(),
            manifest.entries.len()
        )));
    }
    let mut prev_map: HashMap<&str, &FileEntry> =
        prev.files.iter().map(|f| (f.name.as_str(), f)).collect();
    for e in &manifest.entries {
        match prev_map.remove(e.name.as_str()) {
            None => {
                return Err(Error::Upstream(format!(
                    "upstream added {}{range}, cannot resume; check --revision, or delete official_hash.json and start over",
                    e.name
                )));
            }
            Some(p) if p.sha256 != e.sha256 => {
                return Err(Error::Upstream(format!(
                    "upstream changed: sha256 of {} differs from the record{range}, cannot resume; check --revision, or delete official_hash.json and start over",
                    e.name
                )));
            }
            Some(_) => {}
        }
    }
    Ok(())
}

fn run_tasks(
    state: &mut OfficialHash,
    tasks: &[Task],
    total_bytes: u64,
    state_path: &Path,
    details: &mut HashMap<usize, Vec<String>>,
) -> Result<usize> {
    let workers = gate::max_workers();
    let largest = tasks.iter().max_by_key(|t| t.size).map(|t| t.path.as_path());
    let started = Instant::now();
    gate::report_rates(largest, Algorithm::Sha256, workers);
    let gate = Gate::new(1);
    let mut governor = Governor::new(workers, 1);
    let next = AtomicUsize::new(0);
    // 连续计量"实际读到的字节", 控制器与进度都用它
    let bytes_read = AtomicU64::new(0);

    std::thread::scope(|scope| -> Result<usize> {
        let (tx, rx) = mpsc::channel::<(usize, Verdict)>();

        for _ in 0..workers {
            let tx = tx.clone();
            let gate = &gate;
            let next = &next;
            let bytes_read = &bytes_read;
            scope.spawn(move || {
                loop {
                    // 先领任务再排队占额度; 领不到就退出额度是"正在读"的许可,
                    // 所以空闲 worker 不会占着任务不放
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= tasks.len() {
                        break;
                    }
                    let t = &tasks[i];
                    let v = {
                        let _permit = gate.acquire();
                        evaluate(&t.path, t.size, &t.sha256, bytes_read)
                    };
                    if tx.send((t.idx, v)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);

        // 主线程既是唯一写者, 也是并发控制器
        let mut received = 0usize;
        let mut hash_mismatch = 0usize;

        while received < tasks.len() {
            match rx.recv_timeout(POLL) {
                Ok((idx, v)) => {
                    if v.detail.is_empty() {
                        crate::debug!("{} {}", v.state.tag(), state.files[idx].name);
                    } else {
                        crate::debug!(
                            "{} {}  {}",
                            v.state.tag(),
                            state.files[idx].name,
                            v.detail.join(" | ")
                        );
                    }
                    state.files[idx].check = v.state;
                    if v.hash_mismatch {
                        hash_mismatch += 1;
                    }
                    if !v.detail.is_empty() {
                        details.insert(idx, v.detail);
                    }
                    received += 1;
                    // 每条判定结果立即原子落盘, 中断最多重算在途的文件
                    jsonio::save(state_path, state)?;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            let now = gate::read_counter(&bytes_read);
            if governor.tick(&gate, now) {
                gate::print_progress(
                    received,
                    tasks.len(),
                    now,
                    total_bytes,
                    governor.limit(),
                    governor.rate_bps(),
                );
            }

        }

        crate::log::set_progress(None);
        crate::debug!(
            "verify phase finished in {} ms",
            started.elapsed().as_millis()
        );
        Ok(hash_mismatch)
    })
}

/// 判定单个文件
fn evaluate(path: &Path, want_size: u64, want_sha: &str, progress: &AtomicU64) -> Verdict {
    match std::fs::metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Verdict::plain(CheckState::Missing),
        Err(e) => Verdict::with_detail(CheckState::Unreadable, vec![format!("Reason: {e}")]),
        Ok(m) if !m.is_file() => {
            Verdict::with_detail(CheckState::Unreadable, vec!["Reason: not a regular file".into()])
        }
        // 大小不符直接判失败, 不再算哈希
        Ok(m) if m.len() != want_size => Verdict::with_detail(
            CheckState::Fail,
            vec![
                format!("Expected: {want_size}"),
                format!("Actual:   {}", m.len()),
            ],
        ),
        Ok(_) => match hashing::hash_file(path, Algorithm::Sha256, progress) {
            Err(e) => Verdict::with_detail(CheckState::Unreadable, vec![format!("Reason: {e}")]),
            Ok((actual, _)) => {
                if actual == want_sha {
                    Verdict::plain(CheckState::Pass)
                } else {
                    Verdict::mismatch(vec![
                        format!("Expected: {want_sha}"),
                        format!("Actual:   {actual}"),
                    ])
                }
            }
        },
    }
}

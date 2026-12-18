use std::sync::atomic::{AtomicBool, Ordering};

/// 结果块最多列这么多行, 超过则只列调用方筛出来的那些
pub const LIST_LIMIT: usize = 200;

/// 标签列固定这么宽, 比最长的标签 `[UNREADABLE]` 再留一档
/// 固定宽度而不是按本轮内容自适应, 是为了让同一轮里所有块以及多轮之间的输出现齐
pub const TAG_WIDTH: usize = 15;

/// 结果行的标签, 全工具一套词
///
/// check 的逐文件状态与 verify 的逐文件结论用的是同一批词, 集中在这里是为了只有
/// 一个来源: 曾经 verify 那边手写了一遍字面量, 改名字就得改两处, 早晚要分叉
pub const PASS: &str = "[PASS]";
pub const FAIL: &str = "[FAIL]";
pub const MISSING: &str = "[MISSING]";
pub const UNREADABLE: &str = "[UNREADABLE]";
pub const ADDED: &str = "[ADDED]";
/// 上游没给内容哈希的文件: 逐行列出来, 说明这次校验没覆盖它
///
/// 它不属于 check 的判定结果 (pass/fail/missing), 只说明报告的范围;
/// 精简模式下与 PASS 行一样省略, 摘要里的 Uncovered 计数照常给出
pub const UNCOVERED: &str = "[UNCOVERED]";
/// 批量/管道模式: stdout 只打非 pass 行与摘要, 单命令单模型全量
static TERSE: AtomicBool = AtomicBool::new(false);

/// 批量模式进入前调用; 单命令路径不调用, 行为不变
pub fn set_terse(on: bool) {
    TERSE.store(on, Ordering::Relaxed);
}

/// 是否处于精简输出 (批量/管道模式): 状态行的归属由它决定
pub fn terse_on() -> bool {
    TERSE.load(Ordering::Relaxed)
}
/// 计数带名词: 1 file / 2 files
///
/// 直接写 "{n} files" 会在 n = 1 时打出 "1 files", 而报告是要贴进工单的
pub fn files(n: usize) -> String {
    match n {
        1 => "1 file".to_string(),
        _ => format!("{n} files"),
    }
}

/// 一行结果: 一个标签, 一个文件名, 若干缩进的明细行
pub struct Row {
    pub tag: &'static str,
    pub name: String,
    pub detail: Vec<String>,
}

impl Row {
    pub fn new(tag: &'static str, name: &str) -> Self {
        Row {
            tag,
            name: name.to_string(),
            detail: Vec::new(),
        }
    }

    pub fn with_detail(tag: &'static str, name: &str, detail: Vec<String>) -> Self {
        Row {
            tag,
            name: name.to_string(),
            detail,
        }
    }
}

/// 打印一批结果行, 标签列定宽, 明细按同样的缩进展开
///
/// 返回实际打印的行数, 调用方据此决定要不要补那个分隔空行 ——
/// 无条件补的话, 一个全通过的目录会打出一份以空行开头的报告;
/// 批量/管道模式 (set_terse) 下还省略 [PASS] 行, 全通过的目录不再刷屏
pub fn print_rows(rows: &[Row]) -> usize {
    let shown_rows: Vec<&Row> = if terse_on() {
        rows.iter()
            .filter(|r| r.tag != PASS && r.tag != UNCOVERED)
            .collect()
    } else {
        rows.iter().collect()
    };
    let total = shown_rows.len();
    let shown = total.min(LIST_LIMIT);

    for r in &shown_rows[..shown] {
        println!(
            "{tag:<width$} {name}",
            tag = r.tag,
            name = r.name,
            width = TAG_WIDTH
        );
        for line in &r.detail {
            println!("{:width$}   {line}", "", width = TAG_WIDTH);
        }
    }
    if shown < total {
        println!(
            "{:width$} ... {} more not listed",
            "",
            total - shown,
            width = TAG_WIDTH
        );
        return shown + 1;
    }
    shown
}

/// 摘要块: 若干个 key: value 加上收尾的 Result
///
/// 键与值都对齐到最长的键, `Result:` 与它们同宽, 所以整块看起来是一张表
pub fn print_summary(pairs: &[(&str, String)], result: &str) {
    let width = pairs
        .iter()
        .map(|(k, _)| k.len() + 1)
        .chain(std::iter::once("Result".len() + 1))
        .max()
        .unwrap_or(7);

    for (k, v) in pairs {
        println!("{:<width$} {v}", format!("{k}:"), width = width);
    }
    println!();
    println!("{:<width$} {result}", "Result:", width = width);
}

/// 一次运行的结论, 摘要块与状态行共用
///
/// 退出码只看"有没有非 pass 条目", 而 WARNING 与 FAIL 都可能退出 1 (集合级差异),
/// 光凭退出码分不出两者, 所以结论要单独传给状态行与批量完成行
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Verdict {
    Pass,
    Warning,
    Fail,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Pass => "PASS",
            Verdict::Warning => "WARNING",
            Verdict::Fail => "FAIL",
        }
    }
}

/// 结论判定, check 与 verify 共用一套词
///
/// FAIL 优先: 有内容或大小不符, 或读不了, 就是 FAIL
/// 没有失败但有缺失或多余, 说明集合不完整但没有任何内容被证明是坏的, 报 WARNING
/// 两者都没有才是 PASS
pub fn verdict_of(failed: usize, missing: usize, added: usize) -> Verdict {
    if failed > 0 {
        Verdict::Fail
    } else if missing > 0 || added > 0 {
        Verdict::Warning
    } else {
        Verdict::Pass
    }
}

/// 摘要块收尾的 Result 文本
pub fn result_of(failed: usize, missing: usize, added: usize) -> &'static str {
    verdict_of(failed, missing, added).label()
}

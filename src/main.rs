mod anchor;
mod check;
mod cli;
mod error;
mod exclude;
mod gate;
mod generate;
mod hashing;
mod jsonio;
mod log;
mod movement;
mod official;
mod path;
mod pool;
mod report;
mod upstream;
mod verify;
mod walk;

use std::process::ExitCode;

use error::{Error, Result};
use upstream::Platform;

/// 工具名与版本, 同时用于 --version 与落入 JSON 的 tool 字段
pub const TOOL: &str = concat!("icheck ", env!("CARGO_PKG_VERSION"));

pub fn now_rfc3339() -> String {
    // 统一用 UTC 秒精度: 记录是给溯源用的, 环境时区与纳秒噪声都不该进内容
    const FORMAT: &[time::format_description::FormatItem<'_>] =
        time::macros::format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]Z");
    time::OffsetDateTime::now_utc()
        .format(FORMAT)
        .expect("fixed-format timestamp formatting cannot fail")
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();

    // --debug 是全局开关, 从任何位置拿走, 不参与各命令的参数解析
    if let Some(pos) = args.iter().position(|a| a == "--debug") {
        args.remove(pos);
        log::enable_debug();
        crate::debug!("argv: icheck {}", args.join(" "));
        crate::debug!(
            "build: {}, cores: {}, ICHECK_WORKERS: {}",
            if cfg!(debug_assertions) {
                "debug (unoptimized)"
            } else {
                "release"
            },
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(0),
            std::env::var("ICHECK_WORKERS").unwrap_or_else(|_| "unset".to_string())
        );
    }

    // --info 恢复全量 INFO: 批量/管道模式默认精简, 单命令不受影响
    if let Some(pos) = args.iter().position(|a| a == "--info") {
        args.remove(pos);
        log::set_info_on();
    }
    // 问用法的人经常把 -h 写在命令后面, 所以 -h/--help 与 -V/--version 也当全局开关接住
    // -v 已经给了 verify 短标志, 版本只剩 -V 与长标志 --version
    if args.iter().any(|a| a == "-h" || a == "--help") {
        print_help();
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|a| a == "-V" || a == "--version") {
        println!("{TOOL}");
        return ExitCode::SUCCESS;
    }

    match dispatch(&args) {
        Ok(code) => code,
        Err(e) => {
            crate::error!("{e}");
            ExitCode::from(e.exit_code())
        }
    }
}

fn dispatch(args: &[String]) -> Result<ExitCode> {
    let Some(command) = args.first() else {
        return Err(Error::Usage(
            "no command given, run `icheck --help` for usage".to_string(),
        ));
    };

    // 标志形态: 第一个参数以 - 开头且是标志调用 (短标志簇 -cgv 或长标志 --check 等),
    // 走组合流水线, 与子命令形态互斥
    if command.starts_with('-') {
        return flag_pipeline(args);
    }

    // 短别名: c / g / v 是 check / generate / verify 的首字母, 进来先归一成全名,
    // 后面全按全名处理, 未知名字照旧落到 unknown_command
    let command = match command.as_str() {
        "c" => "check",
        "g" => "generate",
        "v" => "verify",
        other => other,
    };

    match command {
        "check" => {
            let parsed = check_args(&args[1..])?;
            if parsed.upstream_only {
                return upstream_only_cmd(&parsed);
            }
            let r = cli::classify_positionals(&parsed.positional)?;
            let model = model_argument(&parsed, &r)?;
            // 多模型 = 批量: 精简输出 + 分隔线 + 总表; 单模型保持现状
            let batch = r.roots.len() > 1;
            let mut b = BatchRun::new();
            if batch {
                b.enter();
            }
            let mut worst = ExitCode::SUCCESS;
            for root in &r.roots {
                if batch {
                    b.begin_model(root, "check");
                }
                let (code, verdict) = match run_check_one(
                    root,
                    model.as_deref(),
                    parsed.revision.as_deref(),
                    parsed.source,
                    parsed.force,
                ) {
                    Ok(v) => v,
                    // 单模型的硬错误 (无记录且推导失败 / 上游 404 / 记录损坏):
                    // 打印后按退出码 3 计, 不拖死其他模型
                    Err(e) => {
                        crate::error!("{e}");
                        (ExitCode::from(3), report::Verdict::Fail)
                    }
                };
                if batch {
                    b.done_model(root, step_label("check", code, verdict), code);
                }
                worst = worst_of(worst, code);
            }
            if batch {
                b.summary();
            }
            Ok(worst)
        }
        "generate" => {
            let (positional, force) = path_and_flags(&args[1..], "generate", true)?;
            let r = cli::classify_positionals(&positional)?;
            let batch = r.roots.len() > 1;
            let mut b = BatchRun::new();
            if batch {
                b.enter();
            }
            let mut worst = ExitCode::SUCCESS;
            for root in &r.roots {
                if batch {
                    b.begin_model(root, "generate");
                }
                let (code, verdict) = match run_generate_one(root, force) {
                    Ok(v) => v,
                    // 单模型的硬错误: 打印后按退出码 3 计, 不拖死其他模型
                    Err(e) => {
                        crate::error!("{e}");
                        (ExitCode::from(3), report::Verdict::Fail)
                    }
                };
                if batch {
                    b.done_model(root, step_label("generate", code, verdict), code);
                }
                worst = worst_of(worst, code);
            }
            if batch {
                b.summary();
            }
            Ok(worst)
        }
        "verify" => {
            let (positional, _) = path_and_flags(&args[1..], "verify", false)?;
            let r = cli::classify_positionals(&positional)?;
            let batch = r.roots.len() > 1;
            let mut b = BatchRun::new();
            if batch {
                b.enter();
            }
            let mut worst = ExitCode::SUCCESS;
            for root in &r.roots {
                if batch {
                    b.begin_model(root, "verify");
                }
                let (code, verdict) = match run_verify_one(root) {
                    Ok(v) => v,
                    // 单模型的硬错误 (无锚点 / 记录损坏): 打印后按退出码 3 计,
                    // 不拖死其他模型
                    Err(e) => {
                        crate::error!("{e}");
                        (ExitCode::from(3), report::Verdict::Fail)
                    }
                };
                if batch {
                    b.done_model(root, step_label("verify", code, verdict), code);
                }
                worst = worst_of(worst, code);
            }
            if batch {
                b.summary();
            }
            Ok(worst)
        }
        "help" => {
            print_help();
            Ok(ExitCode::SUCCESS)
        }
        "version" => {
            println!("{TOOL}");
            Ok(ExitCode::SUCCESS)
        }
        other => Err(unknown_command(other)),
    }
}

/// 批量/管道模式: 一次跑多于一步, 或不止一个模型
///
/// 精简输出 (省 pass 行, 关普通 INFO), 每模型完成打一行结果,
/// 全部跑完打总表; 单命令单模型不进这里, 输出一行不改
struct BatchRun {
    /// 完成行: (模型路径, 状态文案, 该模型退出码)
    rows: Vec<(String, String, ExitCode)>,
}

impl BatchRun {
    fn new() -> Self {
        BatchRun { rows: Vec::new() }
    }

    /// 进入批量模式: 打开精简输出
    fn enter(&self) {
        report::set_terse(true);
        log::set_info_off(true);
    }

    /// 每个模型开始: 进度行带模型名 (上下文拼进每次重画)
    fn begin_model(&self, root: &std::path::Path, step: &str) {
        log::set_progress_ctx(Some(format!("{} [{step}]", root.display())));
    }

    /// 每个模型完成: `[ 3/14] <path>  check PASS 91/91 files, 3m12s`
    ///
    /// 序号对齐两位; 非终端环境与终端格式一致, 只是不做原地刷新
    fn done_model(&mut self, root: &std::path::Path, status: String, code: ExitCode) {
        log::set_progress_ctx(None);
        let idx = self.rows.len() + 1;
        log::raw_line(&format!("[{:>2}] {}  {}", idx, root.display(), status));
        self.rows.push((root.display().to_string(), status, code));
    }

    /// 全部跑完: 总表, 序号 | 路径 | 结果 | 退出码
    fn summary(&self) {
        if self.rows.is_empty() {
            return;
        }
        log::raw_line("");
        log::raw_line("== Summary ==");
        for (i, (root, status, code)) in self.rows.iter().enumerate() {
            log::raw_line(&format!(
                "[{:>2}] {}  {}, exit {}",
                i + 1,
                root,
                status,
                rank_of(*code)
            ));
        }
    }
}

/// 一步的结果文案, 完成行/总表共用: 步 | 结论
///
/// 结论与退出码分开: 仅集合级差异时退出 1 但结论是 WARNING, 不是 FAIL;
/// 输出只用 ASCII, 老旧终端与串口控制台都能显示
fn step_label(step: &str, code: ExitCode, verdict: report::Verdict) -> String {
    if rank_of(code) == 3 {
        return format!("{step} error");
    }
    match verdict {
        report::Verdict::Pass => format!("{step} PASS"),
        report::Verdict::Warning => format!("{step} WARNING"),
        report::Verdict::Fail => format!("{step} FAIL (exit {})", rank_of(code)),
    }
}

/// `--upstream-only`: 逐模型打印上游移动报告, 退出码 0 (无移动/基线) / 1 (有移动) / 3 (错误)
fn upstream_only_cmd(parsed: &CheckArgs) -> Result<ExitCode> {
    if parsed.force {
        return Err(Error::Usage(
            "-f does not apply to --upstream-only; it never hashes the local model".to_string(),
        ));
    }
    let r = cli::classify_positionals(&parsed.positional)?;
    let model = model_argument(parsed, &r)?;
    let batch = r.roots.len() > 1;
    let mut worst = 0u8;
    for root in &r.roots {
        let block = match cli::resolve_check(root, model.as_deref(), parsed.source) {
            Ok((model_id, platform)) => match check::run_upstream_only(
                root,
                platform,
                &model_id,
                parsed.revision.as_deref(),
            ) {
                Ok(out) => {
                    worst = worst.max(out.status.exit_code());
                    movement::render_report(&movement::Report {
                        path: batch.then_some(root.as_path()),
                        model_id: &model_id,
                        commit_old: out.commit_old.as_deref(),
                        commit_new: out.commit_new.as_deref(),
                        diff: out.diff.as_ref(),
                        legacy_uncovered: out.legacy_uncovered,
                        tracked_total: out.tracked_total,
                        uncovered_total: out.uncovered_total,
                        status: out.status,
                    })
                }
                Err(e) => {
                    crate::error!("{e}");
                    worst = worst.max(3);
                    movement::render_error(batch.then_some(root.as_path()), &model_id)
                }
            },
            Err(e) => {
                crate::error!("{e}");
                worst = worst.max(3);
                movement::render_error(batch.then_some(root.as_path()), &root.display().to_string())
            }
        };
        print!("{block}");
    }
    Ok(ExitCode::from(worst))
}

fn run_check_one(
    root: &std::path::Path,
    model_given: Option<&str>,
    revision: Option<&str>,
    source: Option<Platform>,
    force: bool,
) -> Result<(ExitCode, report::Verdict)> {
    let (model_id, platform) = cli::resolve_check(root, model_given, source)?;
    crate::info!("Root: {}", root.display());
    warn_unoptimized();
    let outcome = check::run(root, platform, &model_id, revision, force)?;
    let code = finish(outcome.non_pass, outcome.hash_mismatch);
    // 缺失不算失败, 它是集合不完整: FAIL 与 WARNING 都可能退出 1,
    // 结论必须从计数重新判, 不能只看退出码
    let verdict = report::verdict_of(outcome.non_pass - outcome.missing, outcome.missing, 0);
    let mut numbers = format!("{}/{}", outcome.files_pass, outcome.files_total);
    if outcome.uncovered > 0 {
        numbers.push_str(&format!(", {} uncovered", outcome.uncovered));
    }
    // 单命令末尾状态行 (批量模式的行由 BatchRun 打)
    status_line(
        "check",
        &status_detail(
            verdict,
            code,
            &numbers,
            outcome.missing,
            0,
            outcome.uncovered,
            outcome.elapsed,
        ),
    );
    Ok((code, verdict))
}

fn run_generate_one(root: &std::path::Path, force: bool) -> Result<(ExitCode, report::Verdict)> {
    crate::info!("Root: {}", root.display());
    warn_unoptimized();
    let outcome = generate::run(root, force)?;
    let code = finish(outcome.non_pass, 0);
    let verdict = if outcome.non_pass == 0 {
        report::Verdict::Pass
    } else {
        report::Verdict::Fail
    };
    let numbers = format!("{} files", outcome.files_anchored);
    status_line(
        "generate",
        &status_detail(verdict, code, &numbers, 0, 0, 0, outcome.elapsed),
    );
    Ok((code, verdict))
}

fn run_verify_one(root: &std::path::Path) -> Result<(ExitCode, report::Verdict)> {
    crate::info!("Root: {}", root.display());
    warn_unoptimized();
    let outcome = verify::run(root)?;
    let code = finish(outcome.non_pass, outcome.hash_mismatch);
    // added 与 missing 一样是集合级差异, 都不进 Failed, 所以判 FAIL 的不是它们
    let failed = outcome.non_pass - outcome.missing - outcome.added;
    let verdict = report::verdict_of(failed, outcome.missing, outcome.added);
    let numbers = format!("{}/{}", outcome.files_pass, outcome.files_total);
    status_line(
        "verify",
        &status_detail(
            verdict,
            code,
            &numbers,
            outcome.missing,
            outcome.added,
            0,
            outcome.elapsed,
        ),
    );
    Ok((code, verdict))
}

/// 状态行的结果段: 结论 | 数字 | 细节 | 耗时
///
/// 结论来自 verdict 而不是退出码: WARNING (集合不完整) 与 FAIL (内容损坏)
/// 都可能退出 1, 只看退出码会把 WARNING 标成 FAIL
fn status_detail(
    verdict: report::Verdict,
    code: ExitCode,
    numbers: &str,
    missing: usize,
    added: usize,
    uncovered: usize,
    elapsed: std::time::Duration,
) -> String {
    let t = log::fmt_duration(elapsed);
    match verdict {
        report::Verdict::Pass => format!("PASS {numbers}, {t}"),
        report::Verdict::Warning => {
            let mut parts = Vec::new();
            if missing > 0 {
                parts.push(format!("missing {missing}"));
            }
            if added > 0 {
                parts.push(format!("added {added}"));
            }
            if uncovered > 0 {
                parts.push(format!("{uncovered} uncovered"));
            }
            format!("WARNING {}, {t}", parts.join(", "))
        }
        report::Verdict::Fail => format!("FAIL exit {}, {t}", rank_of(code)),
    }
}

/// 打一条状态行到 stderr: 图标 | 命令 | 结果 | 数字 | 耗时
///
/// 批量模式由 BatchRun 拼序号前缀后转 raw_line; 单命令直接打
fn status_line(step: &str, detail: &str) {
    if crate::report::terse_on() {
        // 批量模式: 完成行由 BatchRun 统一打 (带序号), 这里不打
        return;
    }
    log::raw_line(&format!("{step} {detail}"));
}

/// 多模型取最差 (0 < 1 < 2 < 3), 传数值比较
fn worst_of(a: ExitCode, b: ExitCode) -> ExitCode {
    let (av, bv) = (rank_of(a), rank_of(b));
    if bv > av { b } else { a }
}

/// 退出码的排序值: 按错误严重程度排, 同码同值
fn rank_of(code: ExitCode) -> u8 {
    if code == ExitCode::SUCCESS {
        0
    } else if code == ExitCode::from(1) {
        1
    } else if code == ExitCode::from(2) {
        2
    } else {
        3
    }
}

/// 标志调用的解析结果: 要跑哪几步, 剩下传给各步的参数
pub struct FlagPlan {
    pub check: bool,
    pub generate: bool,
    pub verify: bool,
    pub rest: Vec<String>,
}

/// 组合里 generate 步拿不拿 -f (verify 不收 -f)
///
/// 有 check 时 rest 整体归 check (路径/模型 ID/--source/--revision/-f 都只它认),
/// generate 复用 check 的 -f; 无 check 时从 rest 取
pub fn split_force(plan: &FlagPlan) -> bool {
    plan_force(&plan.rest)
}

/// 组合模式: 忽略书写顺序, 固定按 check -> generate -> verify 执行
///
/// 语义依赖决定了顺序 (generate 读 check 的产物, verify 读 generate 的产物),
/// 写 -vc 也先跑 check; 任一步退出码非 0 即停, 全过返回 0
///
/// 参数分派: <path> 三段共用; --source/--revision 与模型 ID 传给 check 步;
/// -f 同时传给 check 与 generate (verify 不收 -f, 现状不变)
fn flag_pipeline(args: &[String]) -> Result<ExitCode> {
    let plan = parse_flags(args)?;

    // --upstream-only 挂在 check 上: 与 -g/-v 组合直接拒绝,
    // 单独出现时整行走只读的上游报告
    if plan.rest.iter().any(|a| a == "--upstream-only") {
        if plan.generate || plan.verify {
            return Err(Error::Usage(
                "--upstream-only only applies to check; it cannot be combined with -g or -v"
                    .to_string(),
            ));
        }
        let parsed = check_args(&plan.rest)?;
        return upstream_only_cmd(&parsed);
    }

    // 位置参数按要跑的步语义解析出根列表: check 在场时整行归 check 的形状
    // (目录们 + 可选老式 ID), 否则目录们
    let (roots, model_id) = if plan.check {
        let parsed = check_args(&plan.rest)?;
        let r = cli::classify_positionals(&parsed.positional)?;
        let model = model_argument(&parsed, &r)?;
        (r.roots, model)
    } else if plan.generate {
        let (positional, _) = path_and_flags(&plan.rest, "generate", true)?;
        let r = cli::classify_positionals(&positional)?;
        (r.roots, None)
    } else {
        let (positional, _) = path_and_flags(&plan.rest, "verify", false)?;
        let r = cli::classify_positionals(&positional)?;
        (r.roots, None)
    };

    // 批量 = 多步或多模型: 精简输出 + 分隔线 + 总表; 单步单模型保持现状
    let steps = [plan.check, plan.generate, plan.verify]
        .iter()
        .filter(|b| **b)
        .count();
    let batch = steps > 1 || roots.len() > 1;
    let mut b = BatchRun::new();
    if batch {
        b.enter();
    }

    // 每个根独立跑完自己的管道; 单模型内短路, 模型间互不影响, 退出码取最差
    let mut worst = ExitCode::SUCCESS;
    for root in &roots {
        if batch {
            b.begin_model(root, "check");
        }
        let (code, labels) = match run_pipeline_one(root, &plan, model_id.as_deref()) {
            Ok((code, labels)) => (code, labels),
            // 单模型的硬错误: 打印后按退出码 3 计, 不拖死其他模型
            Err(e) => {
                crate::error!("{e}");
                (ExitCode::from(3), Vec::new())
            }
        };
        if batch {
            let status = if labels.is_empty() {
                "error".to_string()
            } else {
                labels.join(" | ")
            };
            b.done_model(root, status, code);
        }
        worst = worst_of(worst, code);
    }
    if batch {
        b.summary();
    }
    Ok(worst)
}

/// 单个模型的组合管道: 固定 check -> generate -> verify, 首个非 0 退出码即停
fn run_pipeline_one(
    root: &std::path::Path,
    plan: &FlagPlan,
    model_id: Option<&str>,
) -> Result<(ExitCode, Vec<String>)> {
    let mut labels: Vec<String> = Vec::new();

    if plan.check {
        // check 步: --source/--revision 与显式 ID 从 rest 里再解一次,
        // 传给本模型的 check (多模型时只有路径属于各自的模型)
        let parsed = check_args(&plan.rest)?;
        let (code, verdict) = run_check_one(
            root,
            model_id,
            parsed.revision.as_deref(),
            parsed.source,
            parsed.force,
        )?;
        labels.push(step_label("check", code, verdict));
        if code != ExitCode::SUCCESS {
            return Ok((code, labels));
        }
        // generate 顺路: 复用 root 与 force; verify 收尾
        if plan.generate {
            let (code, verdict) = run_generate_one(root, parsed.force)?;
            labels.push(step_label("generate", code, verdict));
            if code != ExitCode::SUCCESS {
                return Ok((code, labels));
            }
        }
    } else if plan.generate {
        let force = plan_force(&plan.rest);
        let (code, verdict) = run_generate_one(root, force)?;
        labels.push(step_label("generate", code, verdict));
        if code != ExitCode::SUCCESS {
            return Ok((code, labels));
        }
    }

    if plan.verify {
        let (code, verdict) = run_verify_one(root)?;
        labels.push(step_label("verify", code, verdict));
        return Ok((code, labels));
    }

    Ok((ExitCode::SUCCESS, labels))
}

/// 拆好的参数里有没有 -f
fn plan_force(args: &[String]) -> bool {
    args.iter().any(|a| a == "-f" || a == "--force")
}

/// 解析标志调用: 前缀里的 -c/-g/-v 短标志簇与 --check/--generate/--verify 长标志
/// 都算步选择, 可以写任意个; 遇到第一个非标志参数就停止收集
///
/// 短标志簇里混进别的字母 (如 -cf) 按打错处理, 借 unknown_option 的提示机制;
/// 剩下参数原样交给各步的解析器, 让用户拿到他们习惯的报错
pub fn parse_flags(args: &[String]) -> Result<FlagPlan> {
    let mut plan = FlagPlan {
        check: false,
        generate: false,
        verify: false,
        rest: Vec::new(),
    };

    let mut idx = 0;
    while idx < args.len() {
        match args[idx].as_str() {
            "--check" => plan.check = true,
            "--generate" => plan.generate = true,
            "--verify" => plan.verify = true,
            // 遇到其他长选项 (如 --source/--revision) 就归 rest 交给后续解析
            other if other.starts_with("--") => break,
            other if other.starts_with('-') => {
                let chars: Vec<char> = other.chars().skip(1).collect();
                let has_step = chars.iter().any(|&c| c == 'c' || c == 'g' || c == 'v');
                if !has_step {
                    // 完全不含 c/g/v 的短选项 (如 -f): 归 rest, 交给步解析器,
                    // 错误消息才能带正确的步名 (verify: / generate:)
                    break;
                }
                for ch in chars {
                    match ch {
                        'c' => plan.check = true,
                        'g' => plan.generate = true,
                        'v' => plan.verify = true,
                        // 簇里混进别的字母按打错的短选项处理
                        bad => {
                            return Err(unknown_option("flag", &format!("-{bad}")));
                        }
                    }
                }
            }
            // 路径 / 模型 ID 等非标志参数起, 收集停止
            _ => break,
        }
        idx += 1;
    }

    if !plan.check && !plan.generate && !plan.verify {
        return Err(Error::Usage(
            "no steps given, try -c, -g, -v or a cluster like -cgv".to_string(),
        ));
    }

    plan.rest = args[idx..].to_vec();
    Ok(plan)
}

/// debug 构建下哈希慢约 20 倍, 而从输出里完全看不出来 —— 开工前直接说破
///
/// 生产机上跑过 debug 二进制, 单线程 SHA-256 只有 0.03 GB/s, 被误当成存储或
/// CPU 配额的问题查了很久, 所以这里主动提示, 免得再踩
fn warn_unoptimized() {
    #[cfg(debug_assertions)]
    crate::warn!(
        "unoptimized build, hashing runs roughly 20x slower; rebuild with `cargo build --release`"
    );
}

/// 提示用的词表
const COMMANDS: [&str; 4] = ["check", "generate", "verify", "help"];
const OPTIONS: [&str; 9] = [
    "-h",
    "--help",
    "-V",
    "--version",
    "--debug",
    "-f",
    "--force",
    "--revision",
    "--source",
];
/// 来源名, 打错时用来提示
const SOURCES: [&str; 4] = ["ms", "modelscope", "hf", "huggingface"];
/// 只在某个命令下有意义的选项, 用错了就直接说清它属于谁
const COMMAND_ONLY: [(&str, &str); 6] = [
    ("-f", "check and generate"),
    ("--force", "check and generate"),
    ("--revision", "check"),
    ("--source", "check"),
    ("--model", "check"),
    ("--upstream-only", "check"),
];
const HELP_HINT: &str = "run `icheck --help` for usage";

/// 命令名打错时的提示
fn unknown_command(got: &str) -> Error {
    Error::Usage(match suggest(got, &COMMANDS) {
        Some(s) => format!("unknown command: {got}, did you mean `{s}`?"),
        None => format!("unknown command: {got}, {HELP_HINT}"),
    })
}

/// check 的位置参数给多了
///
/// 最常见的多给一个就是旧写法 `check <path> <source> <model>`: 来源已经改成 --source,
/// 所以这里要认出来并给出新写法, 否则老习惯会撞在一句干巴巴的"参数太多"上
fn too_many_args(positional: &[String]) -> String {
    if let Some(platform) = positional.get(1).and_then(|v| Platform::parse(v)) {
        return format!(
            "check takes <path> and <author>/<model>, the platform moved to an option, try: icheck check {} --source {} {}",
            positional[0],
            platform.as_str(),
            positional[2..].join(" ")
        );
    }
    format!(
        "check takes at most <path> and <author>/<model>, got {} arguments",
        positional.len()
    )
}

/// 来源名打错时的提示
fn unknown_source(got: &str) -> Error {
    Error::Usage(match suggest(got, &SOURCES) {
        Some(s) => format!("unknown source: {got}, did you mean `{s}`?"),
        None => format!("unknown source: {got}, use ms or hf"),
    })
}

/// 选项不认识的提示: 先看它是不是别的命令的选项, 再猜最接近的那个
fn unknown_option(command: &str, got: &str) -> Error {
    if let Some((_, owner)) = COMMAND_ONLY.iter().find(|(o, _)| *o == got) {
        return Error::Usage(format!(
            "{command}: unknown option {got}, it only applies to {owner}"
        ));
    }
    Error::Usage(match suggest(got, &OPTIONS) {
        Some(s) => format!("{command}: unknown option {got}, did you mean `{s}`?"),
        None => format!("{command}: unknown option {got}, {HELP_HINT}"),
    })
}

/// 最接近的候选, 差太远就不猜
///
/// 一两个字符的选项也不猜: `-x` 到 `-f` 的距离同样是 1, 猜了只会误导
fn suggest<'a>(got: &str, candidates: &[&'a str]) -> Option<&'a str> {
    if got.chars().count() < 3 {
        return None;
    }
    candidates
        .iter()
        .map(|c| (*c, edit_distance(got, c)))
        .filter(|(c, d)| *d <= 2 && *d * 2 < c.chars().count())
        .min_by_key(|(_, d)| *d)
        .map(|(c, _)| c)
}

/// 编辑距离, 只用来判断"是不是打错了", 输入都很短
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];

    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// 退出码: 0 通过 / 1 仅集合级差异 / 2 内容不符 / 3 工具, 上游, 数据或用法故障(见 error)
fn finish(failed: usize, hash_mismatch: usize) -> ExitCode {
    if failed == 0 {
        ExitCode::SUCCESS
    } else if hash_mismatch > 0 {
        ExitCode::from(2)
    } else {
        ExitCode::from(1)
    }
}

/// generate / verify 的位置参数: 每个都是模型目录, 可以给多个;
/// 省掉就用当前目录往上找
fn path_and_flags(
    args: &[String],
    command: &str,
    allow_force: bool,
) -> Result<(Vec<String>, bool)> {
    let mut positional = Vec::new();
    let mut force = false;

    for a in args {
        match a.as_str() {
            "-f" | "--force" if allow_force => force = true,
            other if other.starts_with('-') => {
                return Err(unknown_option(command, other));
            }
            other => positional.push(other.to_string()),
        }
    }

    Ok((positional, force))
}

/// check 的位置参数 (都是目录) 与选项
///
/// 模型 ID 走 --model; 老式的第二位置参数仍接受, 但打弃用警告
#[derive(Debug)]
struct CheckArgs {
    positional: Vec<String>,
    revision: Option<String>,
    source: Option<Platform>,
    model: Option<String>,
    force: bool,
    /// 只比对上游, 不哈希本地: 报告的移动信息, 不写记录
    upstream_only: bool,
}

fn check_args(args: &[String]) -> Result<CheckArgs> {
    let mut parsed = CheckArgs {
        positional: Vec::new(),
        revision: None,
        source: None,
        model: None,
        force: false,
        upstream_only: false,
    };
    let mut it = args.iter();

    while let Some(a) = it.next() {
        match a.as_str() {
            "--revision" => {
                let v = it
                    .next()
                    .ok_or_else(|| Error::Usage("--revision requires a value".to_string()))?;
                parsed.revision = Some(v.clone());
            }
            "--source" => {
                let v = it
                    .next()
                    .ok_or_else(|| Error::Usage("--source requires a value".to_string()))?;
                parsed.source = Some(Platform::parse(v).ok_or_else(|| unknown_source(v))?);
            }
            "--model" => {
                let v = it
                    .next()
                    .ok_or_else(|| Error::Usage("--model requires a value".to_string()))?;
                if !cli::looks_like_model_id(v) {
                    return Err(Error::Usage(format!(
                        "--model wants <author>/<model>, got {v}"
                    )));
                }
                parsed.model = Some(v.clone());
            }
            "-f" | "--force" => parsed.force = true,
            "--upstream-only" => parsed.upstream_only = true,
            // 选项跟在位置参数后面时最容易打错, 不能默默当成路径收下
            other if other.starts_with('-') => return Err(unknown_option("check", other)),
            other => parsed.positional.push(other.to_string()),
        }
    }
    Ok(parsed)
}

/// 选出本轮的模型 ID: --model 优先, 老式位置参数次之, 都没有交给记录/路径推导
///
/// 两个都给是用法错误: 两种写法叠在一起只会让人猜哪个生效;
/// 老式位置参数打一次弃用警告 (不按模型重复打)
fn model_argument(parsed: &CheckArgs, r: &cli::ClassifyResult) -> Result<Option<String>> {
    if parsed.model.is_some() && r.model_from_positional {
        return Err(Error::Usage(
            "give the model id once: --model or the bare positional form, not both".to_string(),
        ));
    }
    if let Some(id) = &parsed.model {
        if r.roots.len() > 1 {
            return Err(Error::Usage(format!(
                "--model applies to a single directory, got {} of them",
                r.roots.len()
            )));
        }
        return Ok(Some(id.clone()));
    }
    if r.model_from_positional {
        if r.roots.len() > 1 {
            return Err(Error::Usage(too_many_args(&parsed.positional)));
        }
        crate::warn!("the positional model id is deprecated, use --model <id> instead");
        return Ok(r.model_id.clone());
    }
    Ok(None)
}

fn print_help() {
    println!("iCheck - AI model integrity checker");
    println!();
    println!("Usage:");
    println!("  icheck -cgv [<dir>...] [--model <id>] [--source <name>] [--revision <rev>] [-f]");
    println!("  icheck --check --generate --verify [<dir>...] ...");
    println!(
        "  icheck check [<dir>...] [--model <author>/<model>] [--source <name>] [--revision <rev>] [-f|--force]"
    );
    println!(
        "  icheck check --upstream-only [<dir>...] [--model <id>] [--source <name>] [--revision <rev>]"
    );
    println!("  icheck generate [<dir>...] [-f|--force]");
    println!("  icheck verify [<dir>...]");
    println!();
    println!("Defaults:");
    println!(
        "  <dir>             one or more model directories; without any the current directory"
    );
    println!(
        "                    is used, or the nearest parent holding .iCheck. the model id for"
    );
    println!("                    check comes from the record, else from the last two path parts");
    println!(
        "  --model <id>      an explicit <author>/<model> (single directory only), overriding the record"
    );
    println!("  --source          the platform recorded there, else ms");
    println!();
    println!("Steps (run in this order no matter how you write them):");
    println!("  -c, --check     fetch upstream hashes and verify the local model");
    println!("  -g, --generate  build the local anchor from official_hash.json");
    println!("  -v, --verify    verify the local model against the anchor");
    println!();
    println!("Commands (the same steps, one at a time):");
    println!("  check (c)     same as -c");
    println!("  generate (g)  same as -g");
    println!("  verify (v)    same as -v");
    println!("  help          show this help");
    println!();
    println!("Source:");
    println!("  ms   ModelScope (default)");
    println!("  hf   HuggingFace");
    println!();
    println!("Options:");
    println!("  -h, --help      show this help");
    println!("  -V, --version   show the version");
    println!("  --debug         print detailed diagnostics (timings, windows, per-file verdicts)");
    println!(
        "  --info          show all INFO lines (batch and pipeline modes trim them by default)"
    );
    println!("  --source <name> check: platform to fetch the official hashes from (ms, hf)");
    println!("  --model <id>    check: explicit <author>/<model>, overriding the record; the");
    println!("                  bare positional form still works but is deprecated");
    println!("  --revision <r>  check: pin an upstream revision (default: the platform default)");
    println!("  --upstream-only check: report upstream commit and file movement without reading");
    println!("                  the local model; exits 0 (unchanged/baseline), 1 (changed),");
    println!("                  3 (error)");
    println!("  -f, --force     check: re-verify even if the previous check completed");
    println!(
        "                  generate: re-anchor even if an anchor exists or the official check has not fully passed"
    );
    println!();
    println!("Combined steps stop at the first non-zero exit code; in a -cgv run");
    println!("-f goes to both check and generate, and <path> is shared by all steps.");
    println!("Each directory runs its own pipeline; one model failing does not stop the");
    println!("others, and the exit code is the worst of them.");
    println!();
    println!("Default ignores (never reported, not part of any baseline):");
    println!("  .msc  .mv  .DS_Store  Thumbs.db  .Spotlight-V100  desktop.ini  __MACOSX");
    println!("Per-model excludes: <root>/.iCheck/exclude, one glob per line; check");
    println!("refuses to resume when that list changed, -f rebuilds the baseline.");
    println!();
    println!("Exit codes:");
    println!("  0  all good");
    println!("  1  set-level differences only (missing / added / size / unreadable)");
    println!("  2  at least one content hash mismatch");
    println!("  3  tool, upstream, data or usage failure");
    println!();
    println!("Environment:");
    println!("  ICHECK_WORKERS  hard limit on worker threads (default: cores, tuned at runtime)");
}

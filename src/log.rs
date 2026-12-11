use std::fmt;
use std::io::{IsTerminal, Write};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// 统一输出口, 所有日志只能从这里出去
///
/// 规范:
///   - 报告走 stdout, 日志走 stderr, 这样 `> report.txt 2> run.log` 两边都干净
///   - 级别只有四个: DEBUG INFO WARN ERROR
///   - 只有 DEBUG 带时间戳: 交互使用时不需要, 排查时需要
///   - 打日志前先清掉进度行, 进度行不带换行, 不清就会接成 "workers: 8DEBUG: ..."
///   - 一个事件一行, 不打印多行日志
///
/// 级别与退出码一致: ERROR 只用于退出码 3 的故障,
/// 校验不通过(退出码 1 / 2)是"干完了活", 不是错误
static DEBUG_ON: AtomicBool = AtomicBool::new(false);

/// 批量/管道模式默认关掉普通 INFO, 只留关键行
///
/// --info 显式恢复, --debug 隐含打开; 单命令单模型不受影响
static INFO_OFF: AtomicBool = AtomicBool::new(false);

/// --info / --debug 显式要求过全量 INFO: 批量模式的精简不再覆盖它
static INFO_FORCE: AtomicBool = AtomicBool::new(false);

/// 当前进度行的内容, 日志打完立刻重画, 免得进度条被日志擦掉
static PROGRESS: Mutex<Option<String>> = Mutex::new(None);

pub fn enable_debug() {
    DEBUG_ON.store(true, Ordering::Relaxed);
    INFO_FORCE.store(true, Ordering::Relaxed);
}

pub fn debug_on() -> bool {
    DEBUG_ON.load(Ordering::Relaxed)
}

/// 批量模式进入前调用: 默认精简 (--info/--debug 显式要求过时不精简)
pub fn set_info_off(off: bool) {
    let forced = INFO_FORCE.load(Ordering::Relaxed);
    INFO_OFF.store(off && !forced, Ordering::Relaxed);
}

/// --info: 恢复全量 INFO, 单命令与批量都生效
pub fn set_info_on() {
    INFO_OFF.store(false, Ordering::Relaxed);
    INFO_FORCE.store(true, Ordering::Relaxed);
}

pub fn info(args: fmt::Arguments<'_>) {
    if INFO_OFF.load(Ordering::Relaxed) {
        return;
    }
    emit("INFO", None, args);
}

pub fn warn(args: fmt::Arguments<'_>) {
    emit("WARN", None, args);
}

pub fn error(args: fmt::Arguments<'_>) {
    emit("ERROR", None, args);
}

/// 排查用, 只有 --debug 才输出
///
/// 带毫秒时间戳: 排查并发问题时"什么时候发生的"和"发生了什么"一样重要,
/// 窗口决策, 逐文件判定, 刷盘节奏都要能按时间排起来看
pub fn debug(args: fmt::Arguments<'_>) {
    if !debug_on() {
        return;
    }
    // 固定格式的格式化不会失败; 用 UTC 保证跨时区排查时时间线一致
    let stamp = time::OffsetDateTime::now_utc()
        .format(&time::macros::format_description!(
            "[hour]:[minute]:[second].[subsecond digits:3]"
        ))
        .expect("fixed-format timestamp formatting cannot fail");
    emit("DEBUG", Some(stamp), args);
}

/// 空行分隔日志块, 同样走 stderr, stdout 只留报告
pub fn blank() {
    write_line("");
}

/// 直接写一行 stderr, 不过级别过滤: 分隔线/总表这类结构行用
pub fn raw_line(text: &str) {
    write_line(text);
}

/// 进度行的模型上下文: 批量/管道模式下带模型名与步骤, 单命令为 None
///
/// 进度内容 (字节数/速率) 由哈希层提供, 上下文由这里统一拼进前缀,
/// 让每个进度行一眼看出"在哪个模型上干活"
static PROGRESS_CTX: Mutex<Option<String>> = Mutex::new(None);

/// 设置进度行上下文 (模型名 + 步骤), None 清除
pub fn set_progress_ctx(ctx: Option<String>) {
    *PROGRESS_CTX.lock().unwrap() = ctx;
    if let Some(t) = progress_text() {
        redraw_progress(&t);
    }
}

/// 拿当前上下文前缀; 供进度行拼接
fn progress_prefix() -> String {
    PROGRESS_CTX
        .lock()
        .unwrap()
        .as_ref()
        .map(|c| format!("{c} "))
        .unwrap_or_default()
}

/// 耗时的人话格式: 秒级 <60s 用 "12s" / "4.5s", 分钟级 "3m12s", 小时级 "1h02m"
pub fn fmt_duration(d: std::time::Duration) -> String {
    fmt_duration_lossy(d.as_secs_f64())
}

/// 同上, 接秒数: ETA 这类本来就是估算, 用 lossy 值就够
pub fn fmt_duration_lossy(secs: f64) -> String {
    if secs < 60.0 {
        format!("{secs:.1}s")
    } else if secs < 3600.0 {
        let m = (secs / 60.0) as u64;
        let s = (secs - m as f64 * 60.0) as u64;
        format!("{m}m{s:02}s")
    } else {
        let h = (secs / 3600.0) as u64;
        let m = ((secs - h as f64 * 3600.0) / 60.0) as u64;
        format!("{h}h{m:02}m")
    }
}

fn emit(level: &str, stamp: Option<String>, args: fmt::Arguments<'_>) {
    let mut line = String::with_capacity(128);
    line.push_str(level);
    line.push_str(": ");
    if let Some(s) = stamp {
        line.push_str(&s);
        line.push(' ');
    }
    line.push_str(&args.to_string());
    write_line(&line);
}

/// 写一行到 stderr
///
/// 先清掉进度行, 写完再把进度行重画回去 —— 顺序反过来会让日志把进度条吃掉
fn write_line(text: &str) {
    let progress = progress_text();
    let mut err = std::io::stderr().lock();
    if progress.is_some() {
        let _ = write!(err, "\r\x1b[2K");
    }
    let _ = writeln!(err, "{text}");
    if let Some(p) = &progress {
        let _ = write!(err, "{p}");
    }
    let _ = err.flush();
}

/// 画进度行, 传 None 收工
///
/// 非终端直接不画: 否则 \r 与转义序列会被写进重定向的日志;
/// 画之前把模型上下文前缀拼上, 批量模式每个进度行都带模型名
pub fn set_progress(text: Option<String>) {
    if !std::io::stderr().is_terminal() {
        return;
    }
    let full = text.map(|t| format!("{}{t}", progress_prefix()));
    {
        *PROGRESS.lock().unwrap() = full.clone();
    }
    if let Some(t) = &full {
        redraw_progress(t);
    } else {
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "\r\x1b[2K");
        let _ = err.flush();
    }
}

/// 重画进度行: 清行再写, 不动锁
fn redraw_progress(text: &str) {
    let mut err = std::io::stderr().lock();
    let _ = write!(err, "\r\x1b[2K{text}");
    let _ = err.flush();
}

/// 取进度行内容后立刻放锁, 免得和 set_progress 反向持锁
fn progress_text() -> Option<String> {
    PROGRESS.lock().unwrap().clone()
}

#[macro_export]
macro_rules! info {
    ($($arg:tt)*) => {
        $crate::log::info(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! warn {
    ($($arg:tt)*) => {
        $crate::log::warn(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! error {
    ($($arg:tt)*) => {
        $crate::log::error(format_args!($($arg)*))
    };
}

#[macro_export]
macro_rules! debug {
    ($($arg:tt)*) => {
        $crate::log::debug(format_args!($($arg)*))
    };
}

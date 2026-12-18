//! 端到端: 真的跑二进制, 只看退出码与两个流上的文本
//!
//! check 要联网, 所以这里覆盖的是 generate / verify 这条锚链:
//! 建目录 -> 建锚点 -> 全通过 -> 改一个字节 -> 必须报 FAIL
//!
//! 顺带把已经定下来的约定钉住: 报告只走 stdout 日志只走 stderr,
//! 以及 0 / 1 / 2 / 3 四个退出码各自的含义

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// cargo 为集成测试注入被测二进制的路径
const BIN: &str = env!("CARGO_BIN_EXE_icheck");

/// 夹具里的四个文件
const NAMES: [&str; 4] = ["config.json", "a.bin", "sub/notes.md", ".gitattributes"];

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("icheck-e2e-{tag}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, bytes).unwrap();
}

/// 建一个已经有 official_hash.json 的模型目录
///
/// generate 只读 check 字段, verify 只比 BLAKE3, 所以 sha256 用占位值就够
/// bad 指定的那一条写成 missing, 用来试"官方没全过"的两条路径
fn model(tag: &str, bad: Option<&str>) -> PathBuf {
    let root = scratch(tag);
    put(&root, "config.json", b"{\"model_type\":\"demo\"}\n");
    put(&root, "a.bin", &[b'a'; 4096]);
    put(&root, "sub/notes.md", b"# demo\n");
    put(&root, ".gitattributes", b"*.bin filter=lfs -text\n");

    let entries: Vec<String> = NAMES
        .iter()
        .map(|name| {
            let size = std::fs::metadata(root.join(name)).unwrap().len();
            let check = if bad == Some(*name) { "missing" } else { "pass" };
            format!(
                r#"{{"name":"{name}","size":{size},"revision":"master","sha256":"{}","check":"{check}"}}"#,
                "0".repeat(64)
            )
        })
        .collect();
    let state = format!(
        r#"{{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{{"platform":"modelscope","model_id":"demo/tiny","url":"https://example.invalid/demo/tiny"}},"files":[{}]}}"#,
        entries.join(",")
    );
    put(
        &root,
        ".iCheck/official/official_hash.json",
        state.as_bytes(),
    );
    root
}

fn run(args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .output()
        .expect("failed to run icheck")
}

fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .args(args)
        .current_dir(dir)
        .output()
        .expect("failed to run icheck")
}

fn code(o: &Output) -> i32 {
    o.status.code().expect("icheck was killed by a signal")
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn root_of(root: &Path) -> &str {
    root.to_str().unwrap()
}

/// 结果块里有没有这一行, 不关心标签与文件名之间的对齐宽度
fn has_row(out: &str, tag: &str, name: &str) -> bool {
    out.lines()
        .any(|l| l.starts_with(tag) && l.trim_end().ends_with(name))
}

/// 摘要块里某个键的值
fn summary(out: &str, key: &str) -> Option<String> {
    let head = format!("{key}:");
    out.lines()
        .find(|l| l.starts_with(&head))
        .map(|l| l[head.len()..].trim().to_string())
}

fn anchor_exists(root: &Path) -> bool {
    root.join(".iCheck/anchor/anchor_index.json").exists()
}

/// `.iCheck` 是目录符号链接时, generate 必须拒绝写入, 链接目标里不能落下任何文件
#[cfg(unix)]
#[test]
fn generate_refuses_a_symlinked_state_directory() {
    let root = model("symlink-generate", None);
    let target = scratch("symlink-generate-target");
    std::fs::remove_dir_all(root.join(".iCheck")).unwrap();
    std::os::unix::fs::symlink(&target, root.join(".iCheck")).unwrap();

    let g = run(&["generate", root_of(&root)]);
    assert_eq!(
        code(&g),
        3,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&g),
        stderr(&g)
    );
    let err = stderr(&g);
    assert!(
        err.contains(".iCheck"),
        "error must name the link path:\n{err}"
    );
    assert!(
        err.contains("symlinked state directories are refused"),
        "error must say symlinked state directories are refused:\n{err}"
    );
    assert!(!anchor_exists(&root));

    let leaked: Vec<_> = std::fs::read_dir(&target)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert!(
        leaked.is_empty(),
        "the link target must receive nothing, found {leaked:?}"
    );
}

/// 读路径同样拒绝: verify 不能穿过符号链接去读锚点
#[cfg(unix)]
#[test]
fn verify_refuses_a_symlinked_state_directory() {
    let root = model("symlink-verify", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    // 把真实的 .iCheck 搬到模型目录之外, 原位置换成指向它的符号链接
    let store = scratch("symlink-verify-store");
    let stored = store.join("state");
    std::fs::rename(root.join(".iCheck"), &stored).unwrap();
    std::os::unix::fs::symlink(&stored, root.join(".iCheck")).unwrap();

    let v = run(&["verify", root_of(&root)]);
    assert_eq!(
        code(&v),
        3,
        "stdout:\n{}\nstderr:\n{}",
        stdout(&v),
        stderr(&v)
    );
    let err = stderr(&v);
    assert!(
        err.contains(".iCheck"),
        "error must name the link path:\n{err}"
    );
    assert!(
        err.contains("symlinked state directories are refused"),
        "error must say symlinked state directories are refused:\n{err}"
    );
}

#[test]
fn generate_then_verify_passes() {
    let root = model("pass", None);

    let g = run(&["generate", root_of(&root)]);
    assert_eq!(code(&g), 0, "{}", stderr(&g));
    assert_eq!(summary(&stdout(&g), "Result").as_deref(), Some("PASS"));
    assert_eq!(summary(&stdout(&g), "Passed").as_deref(), Some("4"));

    let v = run(&["verify", root_of(&root)]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    let out = stdout(&v);
    for name in NAMES {
        assert!(
            has_row(&out, "[PASS]", name),
            "missing a PASS row for {name}:\n{out}"
        );
    }
    assert_eq!(summary(&out, "Result").as_deref(), Some("PASS"));
}

/// 同样长度改一个字节: 是内容不符, 退出码 2
#[test]
fn verify_reports_a_one_byte_change_as_a_hash_mismatch() {
    let root = model("byte", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    let mut data = std::fs::read(root.join("a.bin")).unwrap();
    data[100] ^= 0xFF;
    std::fs::write(root.join("a.bin"), &data).unwrap();

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 2, "{out}");
    assert!(has_row(&out, "[FAIL]", "a.bin"), "{out}");
    assert!(
        out.contains("Expected:") && out.contains("Actual:"),
        "{out}"
    );
    assert_eq!(summary(&out, "Result").as_deref(), Some("FAIL"));
}

/// 长度变了就不必读字节, 是集合级差异, 退出码 1
#[test]
fn verify_reports_a_size_change_as_a_set_level_difference() {
    let root = model("size", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    put(&root, "a.bin", &[b'a'; 5000]);

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 1, "{out}");
    assert!(has_row(&out, "[FAIL]", "a.bin"), "{out}");
    assert_eq!(summary(&out, "Result").as_deref(), Some("FAIL"));
}

#[test]
fn verify_reports_missing_and_added() {
    let root = model("missing", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    std::fs::remove_file(root.join("sub/notes.md")).unwrap();
    put(&root, "extra.txt", b"local addition\n");

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 1, "{out}");
    assert!(has_row(&out, "[MISSING]", "sub/notes.md"), "{out}");
    assert!(has_row(&out, "[ADDED]", "extra.txt"), "{out}");
    // 缺失与多余都不算失败, 只单独计数; 没有内容损坏时 Result 是 WARNING
    assert_eq!(summary(&out, "Failed").as_deref(), Some("0"));
    assert_eq!(summary(&out, "Missing").as_deref(), Some("1"));
    assert_eq!(summary(&out, "Added").as_deref(), Some("1"));
    assert_eq!(summary(&out, "Result").as_deref(), Some("WARNING"));
}

/// 只多出文件: 不算失败但集合不完整, Result WARNING, 退出码 1, Added 单独计数
#[test]
fn verify_reports_added_only_as_a_warning() {
    let root = model("added", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    put(&root, "extra.txt", b"local addition\n");

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 1, "{out}");
    assert!(has_row(&out, "[ADDED]", "extra.txt"), "{out}");
    assert_eq!(summary(&out, "Failed").as_deref(), Some("0"));
    assert_eq!(summary(&out, "Added").as_deref(), Some("1"));
    assert_eq!(summary(&out, "Result").as_deref(), Some("WARNING"));
}

/// 省掉路径: 站在模型目录里直接 verify
#[test]
fn verify_without_a_path_uses_the_current_directory() {
    let root = model("cwd", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    let v = run_in(&root, &["verify"]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    assert!(stderr(&v).contains("INFO: Root: "), "{}", stderr(&v));
    assert_eq!(summary(&stdout(&v), "Result").as_deref(), Some("PASS"));
}

/// 缺失与内容不符同时存在时, FAIL 优先于 WARNING
#[test]
fn verify_reports_fail_when_missing_and_mismatch_coexist() {
    let root = model("mix", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    std::fs::remove_file(root.join("sub/notes.md")).unwrap();
    let mut data = std::fs::read(root.join("a.bin")).unwrap();
    data[0] ^= 0xFF;
    std::fs::write(root.join("a.bin"), &data).unwrap();

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 2, "{out}");
    assert_eq!(summary(&out, "Failed").as_deref(), Some("1"));
    assert_eq!(summary(&out, "Missing").as_deref(), Some("1"));
    assert_eq!(summary(&out, "Result").as_deref(), Some("FAIL"));
}

/// 站在子目录里也能找到模型根
#[test]
fn verify_walks_up_to_the_model_root() {
    let root = model("walkup", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    let v = run_in(&root.join("sub"), &["verify"]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    assert_eq!(summary(&stdout(&v), "Result").as_deref(), Some("PASS"));
}

/// 首次 check 无记录: 模型 ID 从路径最后两级推导, 命令里不用再显式给
#[test]
fn the_first_check_derives_the_model_id_from_the_path() {
    // 推导需要两级路径; 用一个上游必然不存在的模型名, 404 即可钉住"真的在用推导的 ID"
    let root = scratch("first-check").join("icheck-e2e/no-such-model");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("config.json"), b"{}").unwrap();

    let c = run(&["check", root_of(&root)]);
    assert_eq!(code(&c), 3, "{}", stderr(&c));
    assert!(
        stderr(&c).contains("Model ID: icheck-e2e/no-such-model"),
        "{}",
        stderr(&c)
    );
    assert!(
        stderr(&c).contains("404") || stderr(&c).contains("request to upstream failed"),
        "{}",
        stderr(&c)
    );
}

/// 来源名打错
#[test]
fn a_bad_source_suggests_the_closest_one() {
    let c = run(&["check", "/tmp", "--source", "modelscop"]);
    assert_eq!(code(&c), 3);
    assert!(
        stderr(&c).contains("did you mean `modelscope`?"),
        "{}",
        stderr(&c)
    );
}

/// 官方记录来自某个平台时, 不许命令行悄悄换成另一个
#[test]
fn switching_the_source_on_an_existing_record_is_refused() {
    let root = model("switch", None);
    let c = run(&["check", root_of(&root), "--source", "hf"]);
    assert_eq!(code(&c), 3);
    let msg = stderr(&c);
    assert!(msg.contains("cannot switch"), "{msg}");
}

/// 路径不存在要在发请求之前就拦住
#[test]
fn a_missing_path_is_refused_before_any_request() {
    let v = run(&["verify", "/no/such/model/dir"]);
    assert_eq!(code(&v), 3);
    assert!(stderr(&v).contains("no such directory"), "{}", stderr(&v));
}

/// 锚点里带能跳出模型目录的路径时必须直接拒绝, 而不是照着去读
#[test]
fn verify_refuses_an_anchor_with_an_escaping_path() {
    let root = model("escape", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    let hash_path = root.join(".iCheck/anchor/anchor_hash.json");
    let text = std::fs::read_to_string(&hash_path).unwrap();
    let text = text.replace("\"config.json\"", "\"/etc/hostname\"");
    std::fs::write(&hash_path, text).unwrap();

    let v = run(&["verify", root_of(&root)]);
    assert_eq!(code(&v), 3, "{}", stdout(&v));
    assert!(stderr(&v).contains("unsafe path"), "{}", stderr(&v));
}

/// 读不了的条目走另一条分支, 也归到集合级差异
#[test]
fn verify_reports_an_unreadable_entry() {
    let root = model("unreadable", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    // 用目录冒充文件: metadata 成功, 但不是普通文件
    std::fs::remove_file(root.join("sub/notes.md")).unwrap();
    std::fs::create_dir(root.join("sub/notes.md")).unwrap();

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 1, "{out}");
    assert!(has_row(&out, "[UNREADABLE]", "sub/notes.md"), "{out}");
    assert!(out.contains("Reason:"), "{out}");
}

/// 报告只走 stdout, 日志只走 stderr —— 这样重定向任一边都是干净的
#[test]
fn report_and_logs_are_on_separate_streams() {
    let root = model("streams", None);
    let g = run(&["generate", root_of(&root)]);
    let (out, err) = (stdout(&g), stderr(&g));

    assert!(!out.contains("INFO:"), "stdout has a log line:\n{out}");
    assert!(!out.contains("WARN:"), "stdout has a log line:\n{out}");
    assert!(!err.contains("[PASS]"), "stderr has a report row:\n{err}");
    assert!(!err.contains("Result:"), "stderr has a report line:\n{err}");
    assert!(err.contains("INFO: Source: "), "no header log:\n{err}");
}

/// 官方没全过时拒绝建锚点, 且不写出锚点文件
#[test]
fn generate_refuses_without_a_full_official_check() {
    let root = model("refuse", Some("sub/notes.md"));

    let g = run(&["generate", root_of(&root)]);
    let out = stdout(&g);
    assert_eq!(code(&g), 1, "{out}");
    // 拒绝时列出的行用的是 CheckState::tag(), 顺带钉住那套标签
    assert!(has_row(&out, "[MISSING]", "sub/notes.md"), "{out}");
    assert_eq!(summary(&out, "Result").as_deref(), Some("FAIL"));
    assert!(stderr(&g).contains("Refusing to anchor"), "{}", stderr(&g));
    assert!(!anchor_exists(&root), "an anchor was written anyway");
}

#[test]
fn force_anchors_anyway_and_says_so() {
    let root = model("force", Some("sub/notes.md"));

    let g = run(&["generate", root_of(&root), "-f"]);
    assert_eq!(code(&g), 0, "{}", stderr(&g));
    assert!(
        stderr(&g).contains("-f, skipping the official check"),
        "{}",
        stderr(&g)
    );
    assert!(anchor_exists(&root));
}

/// 续跑前先修好官方状态, 否则 verify 会拿一个残缺的锚点当真
#[test]
fn verify_without_an_anchor_is_a_data_failure() {
    let root = model("noanchor", None);
    let v = run(&["verify", root_of(&root)]);
    assert_eq!(code(&v), 3);
    assert!(stderr(&v).contains("run generate first"), "{}", stderr(&v));
}

#[test]
fn an_option_from_another_command_says_which_one() {
    let root = model("hint", None);
    let o = run(&["verify", root_of(&root), "-f"]);
    assert_eq!(code(&o), 3, "{}", stdout(&o));
    assert!(
        stderr(&o).contains("it only applies to check and generate"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn a_typo_suggests_the_closest_command() {
    let o = run(&["veraty", "/tmp"]);
    assert_eq!(code(&o), 3);
    assert!(
        stderr(&o).contains("did you mean `verify`?"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn a_typo_suggests_the_closest_option() {
    let root = model("typo", None);
    let o = run(&["check", root_of(&root), "ms", "a/b", "--revesion", "master"]);
    assert_eq!(code(&o), 3);
    assert!(
        stderr(&o).contains("did you mean `--revision`?"),
        "{}",
        stderr(&o)
    );
}

#[test]
fn no_command_is_a_usage_error() {
    let o = run(&[]);
    assert_eq!(code(&o), 3);
    assert!(stderr(&o).contains("run `icheck --help`"), "{}", stderr(&o));
}

/// 短别名 c / g / v 分别等价于 check / generate / verify
#[test]
fn short_command_names_are_aliases() {
    let root = model("alias", None);

    let g = run(&["g", root_of(&root)]);
    assert_eq!(code(&g), 0, "{}", stderr(&g));
    assert_eq!(summary(&stdout(&g), "Result").as_deref(), Some("PASS"));

    let v = run(&["v", root_of(&root)]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    assert_eq!(summary(&stdout(&v), "Result").as_deref(), Some("PASS"));

    // c == check: 无记录时 ID 从路径推导, 上游 404 后退出码 3, 不依赖旧报错
    let root = scratch("alias-check").join("deepseek-ai/X");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("config.json"), b"{}").unwrap();
    let c = run(&["c", root_of(&root)]);
    assert_eq!(code(&c), 3);
    assert!(
        stderr(&c).contains("Model ID: deepseek-ai/X"),
        "{}",
        stderr(&c)
    );
}

/// -c / -g / -v 分别等价于 check / generate / verify
#[test]
fn flag_letters_match_their_commands() {
    let root = model("flags", None);

    let g = run(&["-g", root_of(&root)]);
    assert_eq!(code(&g), 0, "{}", stderr(&g));
    assert_eq!(summary(&stdout(&g), "Result").as_deref(), Some("PASS"));

    let v = run(&["-v", root_of(&root)]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    assert_eq!(summary(&stdout(&v), "Result").as_deref(), Some("PASS"));

    // -c == check: 无记录时 ID 从路径推导, 上游 404 后退出码 3, 不依赖旧报错
    let root = scratch("flags-check").join("deepseek-ai/X");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("config.json"), b"{}").unwrap();
    let c = run(&["-c", root_of(&root)]);
    assert_eq!(code(&c), 3);
    assert!(
        stderr(&c).contains("Model ID: deepseek-ai/X"),
        "{}",
        stderr(&c)
    );
}

/// -gv / --generate --verify 不触网跑完两步, 长标志与短标志簇等价
///
/// 含 -c 的组合要联网, e2e 不覆盖, 短路语义由下面的失败用例钉住
#[test]
fn combined_flags_run_the_whole_chain() {
    let root = model("chain", None);

    let gv = run(&["-gv", root_of(&root)]);
    let out = stdout(&gv);
    assert_eq!(code(&gv), 0, "{}", stderr(&gv));
    assert_eq!(summary(&out, "Result").as_deref(), Some("PASS"));

    // 独立目录: 同一根目录再 generate 会撞锚点守卫, 那是另一个用例的事
    let long_root = model("chain-long", None);
    let long = run(&["--generate", "--verify", root_of(&long_root)]);
    assert_eq!(code(&long), 0, "{}", stderr(&long));
    assert_eq!(summary(&stdout(&long), "Result").as_deref(), Some("PASS"));
}

/// 组合中途失败即停: generate 拒绝时不往下跑 verify
#[test]
fn combined_flags_stop_at_the_first_failing_step() {
    // official 里 a.bin 记为 missing, generate 无 -f 会拒绝, 退出码 1
    let root = model("chain-short", Some("a.bin"));

    let o = run(&["-gv", root_of(&root)]);
    let out = stdout(&o);
    assert_eq!(code(&o), 1, "{out}");
    assert!(stderr(&o).contains("Refusing to anchor"), "{}", stderr(&o));
    // 没跑到 verify: 锚点没建立, 输出里也没有 verify 的摘要
    assert!(!anchor_exists(&root), "generate should have refused");
    assert!(
        summary(&out, "Anchor").is_none(),
        "verify must not run:\n{out}"
    );
}

/// 组合里 -f 只到 generate: -gv -f 不抱怨, 一路跑完
#[test]
fn combined_flags_pass_f_to_generate_only() {
    let root = model("chain-ff", None);
    // 先生成一次锚点, -f 才有东西可强制
    assert_eq!(code(&run(&["-g", root_of(&root)])), 0);

    let o = run(&["-gv", root_of(&root), "-f"]);
    let out = stdout(&o);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    assert_eq!(summary(&out, "Result").as_deref(), Some("PASS"));
}

/// 只写 -v 时 -f 是别人的选项, 直接说明归属 (带正确的步名前缀)
#[test]
fn lone_verify_flag_rejects_f() {
    let root = model("chain-vf", None);
    let o = run(&["-v", root_of(&root), "-f"]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(
        stderr(&o).contains("verify: unknown option -f, it only applies to check and generate"),
        "{}",
        stderr(&o)
    );
}

/// 只有 -f 没有任何步: 按用法错误处理, 提示要给步
#[test]
fn lone_f_without_any_step_is_a_usage_error() {
    let root = model("chain-lone-f", None);
    let o = run(&["-f", root_of(&root)]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("no steps given"), "{}", stderr(&o));
}

/// -v 已给了 verify, 版本只剩 -V 与 --version
#[test]
fn version_is_uppercase_v_or_long_flag() {
    for args in [vec!["-V"], vec!["--version"]] {
        let o = run(&args);
        assert_eq!(code(&o), 0, "{:?}", args);
        assert!(
            stdout(&o).starts_with("icheck "),
            "{:?} -> {}",
            args,
            stdout(&o)
        );
    }
}

/// 帮助与版本写在命令后面也认
#[test]
fn help_and_version_work_anywhere() {
    for args in [vec!["--help"], vec!["verify", "/nonexistent", "--help"]] {
        let o = run(&args);
        assert_eq!(code(&o), 0, "{:?}", args);
        assert!(
            stdout(&o).contains("Usage:"),
            "{:?} -> {}",
            args,
            stdout(&o)
        );
    }

    let o = run(&["--version"]);
    assert_eq!(code(&o), 0);
    assert!(stdout(&o).starts_with("icheck "), "{}", stdout(&o));
}

/// 多模型: 两个已建锚的目录一条命令都验, 各自出 Result, 整体退出码 0
#[test]
fn multiple_directories_each_verify() {
    let a = model("multi-a", None);
    let b = model("multi-b", None);
    assert_eq!(code(&run(&["generate", root_of(&a)])), 0);
    assert_eq!(code(&run(&["generate", root_of(&b)])), 0);

    let o = run(&["verify", root_of(&a), root_of(&b)]);
    let out = stdout(&o);
    assert_eq!(code(&o), 0, "{}", stderr(&o));
    // 两个模型各一段: State 行两条, Result 两个 PASS
    let states = out.lines().filter(|l| l.starts_with("State:")).count();
    assert_eq!(states, 2, "{out}");
    let results = out
        .lines()
        .filter(|l| l.trim_start().starts_with("Result: PASS"))
        .count();
    assert_eq!(results, 2, "{out}");
}

/// 多模型取最差: 一个坏模型 (内容不符, 退出码 2) 不拦着好模型跑, 整体 2
#[test]
fn multiple_directories_take_the_worst_exit_code() {
    let good = model("multi-good", None);
    let bad = model("multi-bad", None);
    assert_eq!(code(&run(&["generate", root_of(&good)])), 0);
    assert_eq!(code(&run(&["generate", root_of(&bad)])), 0);
    // 坏模型: 同长改一个字节 -> 哈希不符
    let mut data = std::fs::read(bad.join("a.bin")).unwrap();
    data[100] ^= 0xFF;
    std::fs::write(bad.join("a.bin"), &data).unwrap();

    let o = run(&["verify", root_of(&good), root_of(&bad)]);
    let out = stdout(&o);
    assert_eq!(code(&o), 2, "{out}");
    // 好模型照常跑完: 两个 Result 段都在
    let results = out
        .lines()
        .filter(|l| l.trim_start().starts_with("Result:"))
        .count();
    assert_eq!(results, 2, "{out}");
}

/// 多模型组合管道: -gv 每个目录各跑 generate -> verify
#[test]
fn multiple_directories_run_the_pipeline_each() {
    let a = model("multi-gv-a", None);
    let b = model("multi-gv-b", None);

    let o = run(&["-gv", root_of(&a), root_of(&b)]);
    let err = stderr(&o);
    let out = stdout(&o);
    assert_eq!(code(&o), 0, "{err}");
    // 批量模式: 完成行与总表行各 2 (序号前缀同格式), PASS 行省略, 摘要仍在
    assert_eq!(
        err.lines()
            .filter(|l| l.starts_with("[ 1] ") || l.starts_with("[ 2] "))
            .count(),
        4,
        "{err}"
    );
    let anchors = err.lines().filter(|l| l.contains("Anchor:")).count();
    assert_eq!(anchors, 0, "batch mode hides INFO lines: {err}");
    let results = out
        .lines()
        .filter(|l| l.trim_start().starts_with("Result: PASS"))
        .count();
    assert_eq!(results, 4, "{out}");
    // PASS 行本身省略, 摘要块仍在
    assert!(!out.contains("[PASS]"), "batch mode drops pass rows: {out}");
    // 总表在 stderr: 每模型一行
    assert!(err.contains("== Summary =="), "{err}");
    assert!(err.contains("generate PASS"), "{err}");
    assert!(err.contains("verify PASS"), "{err}");
    assert!(anchor_exists(&a) && anchor_exists(&b));
}

/// 单段路径目录: generate 不依赖 ID 推导 (无记录时按老规则拒绝), 证明推导只属于 check
#[test]
fn generate_works_for_a_one_part_directory() {
    let dir = scratch("one-part").join("X");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), b"{}").unwrap();
    // 无 official 记录: generate 报数据错误 (码 3), 不依赖 ID 推导
    let o = run(&["generate", root_of(&dir)]);
    assert_eq!(code(&o), 3, "{}", stderr(&o));
    assert!(stderr(&o).contains("run check first"), "{}", stderr(&o));
}

/// 单模型的硬错误不拖死别的模型: 好模型照常出结果, 整体退出码取最差 (3)
#[test]
fn a_hard_error_in_one_model_does_not_stop_the_others() {
    let good = model("iso-good", None);
    assert_eq!(code(&run(&["generate", root_of(&good)])), 0);
    // 坏目录: 没有 .iCheck, verify 报 "run generate first" (硬错误 3)
    let orphan = scratch("iso-orphan").join("X");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join("config.json"), b"{}").unwrap();

    let o = run(&["verify", root_of(&good), root_of(&orphan)]);
    let out = stdout(&o);
    let err = stderr(&o);
    assert_eq!(code(&o), 3, "{out}");
    // 好模型照常跑完, 结果段在
    assert!(out.contains("Result: PASS"), "{out}");
    // 坏模型的错误也报出来
    assert!(err.contains("run generate first"), "{err}");
}

/// 组合管道同样隔离: 一个模型硬错误, 另一个照常跑完自己的 generate -> verify
#[test]
fn a_hard_error_in_one_pipeline_does_not_stop_the_others() {
    let good = model("iso-gv-good", None);
    let orphan = scratch("iso-gv-orphan").join("X");
    std::fs::create_dir_all(&orphan).unwrap();
    std::fs::write(orphan.join("config.json"), b"{}").unwrap();

    let o = run(&["-gv", root_of(&good), root_of(&orphan)]);
    let out = stdout(&o);
    let err = stderr(&o);
    assert_eq!(code(&o), 3, "{out}");
    // 好模型跑完 generate 与 verify, 两个结果段都在
    assert_eq!(
        out.lines()
            .filter(|l| l.trim_start().starts_with("Result:"))
            .count(),
        2,
        "{out}"
    );
    assert!(err.contains("run check first"), "{err}");
    assert!(anchor_exists(&good));
}

/// 两个模型的硬错误各自报告, 互不拖死, 整体退出码 3
///
/// 推导失败 (<2 级路径) 无法在 e2e 里可靠构造 (临时目录天然带多级前缀),
/// 该分支由 cli 单元测试 derives_the_model_id_from_the_path_tail 钉住;
/// 这里钉的是两个上游 404 的隔离与取最差
#[test]
fn check_hard_errors_are_isolated_per_model() {
    let a = scratch("iso-404-a").join("icheck-e2e/no-such-model-a");
    let b = scratch("iso-404-b").join("icheck-e2e/no-such-model-b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join("config.json"), b"{}").unwrap();
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("config.json"), b"{}").unwrap();

    let o = run(&["check", root_of(&a), root_of(&b)]);
    let err = stderr(&o);
    assert_eq!(code(&o), 3, "{}", stdout(&o));
    // 两个模型的 Root 都出现: 循环没有被第一个错误打断
    assert!(err.contains("no-such-model-a"), "{err}");
    assert!(err.contains("no-such-model-b"), "{err}");
    assert!(
        err.contains("request to upstream failed") || err.contains("unexpected upstream response"),
        "{err}"
    );
}

/// 内置默认忽略: 下载工具与系统垃圾文件不报 ADDED, verify 照常 PASS
#[test]
fn built_in_ignores_never_show_up_as_added() {
    let root = model("builtin-ignore", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    put(&root, ".msc", b"modelscope downloader metadata\n");
    put(&root, ".DS_Store", b"mac junk\n");

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 0, "{out}");
    assert!(!out.contains("[ADDED]"), "{out}");
    assert_eq!(summary(&out, "Result").as_deref(), Some("PASS"));
}

/// 自定义排除: .iCheck/exclude 里的模式命中本地文件, 不与 ADDED 计数
#[test]
fn custom_excludes_hide_matching_files() {
    let root = model("custom-exclude", None);
    // 先写清单再建锚: generate 不感知它, 但 verify 现读清单
    put(&root, ".iCheck/exclude", b"junk.bin\n");
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    put(&root, "junk.bin", b"ignored by the custom list\n");
    put(&root, "extra.txt", b"local addition\n");

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    assert_eq!(code(&v), 1, "{out}");
    // junk.bin 被排除, 只有 extra.txt 算多出来的
    assert!(!out.contains("junk.bin"), "{out}");
    assert!(has_row(&out, "[ADDED]", "extra.txt"), "{out}");
    assert_eq!(summary(&out, "Added").as_deref(), Some("1"));
}

/// 记录里的排除清单与当前 .iCheck/exclude 不一致: check 在联网之前拒绝
#[test]
fn a_changed_exclude_list_refuses_to_resume() {
    let root = scratch("exclude-changed").join("icheck-e2e/model");
    std::fs::create_dir_all(root.join(".iCheck/official")).unwrap();
    std::fs::write(root.join("config.json"), b"{}").unwrap();
    // 记录里写旧清单, 磁盘上写另一个: 口径变了
    let state = r#"{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{"platform":"modelscope","model_id":"demo/tiny","url":"u"},"files":[],"excludes":["old"]}"#;
    std::fs::write(root.join(".iCheck/official/official_hash.json"), state).unwrap();
    std::fs::write(root.join(".iCheck/exclude"), b"new-list\n").unwrap();

    let o = run(&["check", root_of(&root)]);
    let err = stderr(&o);
    assert_eq!(code(&o), 3, "{err}");
    assert!(err.contains("exclude list changed"), "{err}");
    // 拒绝发生在 fetch 之前: 不触网, 错误里没有请求失败
    assert!(!err.contains("request to upstream failed"), "{err}");
}

/// -f 无视清单不一致, 从零重建基线: 拒绝让路, 走到联网那一步
#[test]
fn force_bypasses_the_exclude_list_refusal() {
    let root = scratch("exclude-forced").join("icheck-e2e/model");
    std::fs::create_dir_all(root.join(".iCheck/official")).unwrap();
    std::fs::write(root.join("config.json"), b"{}").unwrap();
    let state = r#"{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{"platform":"modelscope","model_id":"demo/tiny","url":"u"},"files":[],"excludes":["old"]}"#;
    std::fs::write(root.join(".iCheck/official/official_hash.json"), state).unwrap();
    std::fs::write(root.join(".iCheck/exclude"), b"new-list\n").unwrap();

    let o = run(&["check", root_of(&root), "-f"]);
    let err = stderr(&o);
    assert_eq!(code(&o), 3, "{err}");
    assert!(!err.contains("exclude list changed"), "{err}");
    // 离线时下一步是上游请求失败, 证明 -f 真的越过了拒绝
    assert!(
        err.contains("request to upstream failed") || err.contains("unexpected upstream response"),
        "{err}"
    );
}

/// 帮助文本里写明默认忽略清单与自定义排除文件的位置
#[test]
fn help_lists_the_default_ignores_and_the_exclude_file() {
    let o = run(&["--help"]);
    let out = stdout(&o);
    assert_eq!(code(&o), 0, "{out}");
    assert!(out.contains(".msc"), "{out}");
    assert!(out.contains(".iCheck/exclude"), "{out}");
}

/// 批量模式: 好模型 pass 行省略, 坏模型 [FAIL] 行仍在, 总表每模型一行
#[test]
fn batch_mode_keeps_only_the_failing_rows() {
    let good = model("terse-good", None);
    let bad = model("terse-bad", None);
    for root in [&good, &bad] {
        assert_eq!(code(&run(&["generate", root_of(root)])), 0);
    }
    // 坏模型: 同长改一个字节 -> verify FAIL
    let mut data = std::fs::read(bad.join("a.bin")).unwrap();
    data[100] ^= 0xFF;
    std::fs::write(bad.join("a.bin"), &data).unwrap();

    let o = run(&["-v", root_of(&good), root_of(&bad)]);
    let out = stdout(&o);
    let err = stderr(&o);
    assert_eq!(code(&o), 2, "{out}");
    // 好模型的 pass 行省略, 坏模型的 fail 行在
    assert!(!out.contains("[PASS]"), "{out}");
    assert!(has_row(&out, "[FAIL]", "a.bin"), "{out}");
    // 完成行与总表行同前缀: 2 完成行 + 2 总表行
    assert_eq!(
        err.lines()
            .filter(|l| l.starts_with("[ 1] ") || l.starts_with("[ 2] "))
            .count(),
        4,
        "{err}"
    );
    assert!(err.contains("== Summary =="), "{err}");
    assert!(err.contains("verify FAIL (exit 2)"), "{err}");
}

/// --info 恢复批量模式下的全量 INFO 行
#[test]
fn info_flag_restores_the_info_lines_in_batch_mode() {
    let a = model("info-a", None);
    let b = model("info-b", None);
    for root in [&a, &b] {
        assert_eq!(code(&run(&["generate", root_of(root)])), 0);
    }

    let o = run(&["--info", "-v", root_of(&a), root_of(&b)]);
    let err = stderr(&o);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    // INFO 恢复: Anchor 行 (verify 的 INFO) 可见
    assert!(err.contains("INFO: Anchor:"), "{err}");
}

/// 单命令单模型: 输出一行不改, [PASS] 行与 INFO 都在
#[test]
fn single_command_output_stays_full() {
    let root = model("single-full", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);

    let v = run(&["verify", root_of(&root)]);
    let out = stdout(&v);
    let err = stderr(&v);
    assert_eq!(code(&v), 0, "{out}");
    // PASS 行全量, INFO 也在, 无分隔线无总表
    assert!(out.contains("[PASS]"), "{out}");
    assert!(err.contains("INFO: Anchor:"), "{err}");
    assert!(!err.contains("==== Root: "), "{err}");
    assert!(!err.contains("==== Summary ===="), "{err}");
}

/// 批量完成行: 序号前缀, 图标, 结果与耗时字段
#[test]
fn batch_completion_lines_carry_index_icon_and_duration() {
    let a = model("sl-a", None);
    let b = model("sl-b", None);
    for root in [&a, &b] {
        assert_eq!(code(&run(&["generate", root_of(root)])), 0);
    }

    let o = run(&["-v", root_of(&a), root_of(&b)]);
    let err = stderr(&o);
    assert_eq!(code(&o), 0, "{}", stdout(&o));
    // 完成行: [ n] path  verify PASS, 无耗时字段不行 (离线跑得快, 0.0s 也是字段)
    assert!(err.contains("[ 1] "), "{err}");
    assert!(err.contains("verify PASS"), "{err}");
    // 总表分隔线
    assert!(err.contains("== Summary =="), "{err}");
    // 总表行带 exit 码
    assert!(err.contains(", exit 0"), "{err}");
}

/// 单命令末尾状态行: check/generate/verify 各自的结构 (图标 | 命令 | 结果 | 数字 | 耗时)
#[test]
fn single_command_prints_a_final_status_line() {
    let root = model("sl-single", None);

    let g = run(&["generate", root_of(&root)]);
    assert_eq!(code(&g), 0, "{}", stderr(&g));
    assert!(
        stderr(&g).contains("generate PASS ") && stderr(&g).contains(", 0."),
        "{}",
        stderr(&g)
    );

    let v = run(&["verify", root_of(&root)]);
    assert_eq!(code(&v), 0, "{}", stderr(&v));
    assert!(stderr(&v).contains("verify PASS "), "{}", stderr(&v));
}

/// WARNING 状态行带缺失与多余细节
#[test]
fn warning_status_line_lists_missing_and_added() {
    let root = model("sl-warn", None);
    assert_eq!(code(&run(&["generate", root_of(&root)])), 0);
    std::fs::remove_file(root.join("config.json")).unwrap();
    put(&root, "extra.txt", b"extra\n");

    let v = run(&["verify", root_of(&root)]);
    assert_eq!(code(&v), 1, "{}", stderr(&v));
    assert!(
        stderr(&v).contains("verify WARNING missing 1, added 1, "),
        "{}",
        stderr(&v)
    );
}

/// FAIL 状态行: generate 拒绝锚点时给 fail 与退出码
#[test]
fn fail_status_line_shows_exit_code() {
    let root = model("sl-fail", Some("config.json"));

    let g = run(&["generate", root_of(&root)]);
    assert_eq!(code(&g), 1, "{}", stderr(&g));
    assert!(
        stderr(&g).contains("generate FAIL exit 1, "),
        "{}",
        stderr(&g)
    );
}

/// 用本地 HTTP 服务冒充 HuggingFace API, 返回固定的上游清单
///
/// 只接受一个连接: check 对一个模型只抓一次清单, 多余请求会让测试挂住暴露问题
fn serve_manifest(json: &str) -> (u16, std::thread::JoinHandle<()>) {
    serve_manifest_n(json, 1)
}

/// 同上, 但接受固定次数的请求: 批量模式每个模型各抓一次清单
fn serve_manifest_n(json: &str, requests: usize) -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = json.to_string();
    let handle = std::thread::spawn(move || {
        // 客户端可能在触网前就退出 (用法错误), 等不到请求也不能把测试挂死
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut served = 0usize;
        while served < requests {
            match listener.accept() {
                Ok((mut sock, _)) => {
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = sock.write_all(resp.as_bytes());
                    served += 1;
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    if std::time::Instant::now() > deadline {
                        return;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(_) => return,
            }
        }
    });
    (port, handle)
}

fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// 上游不给哈希的文件也要逐行出现在报告里, 只是不参与判定
///
/// 钉三件事: 未覆盖文件有自己的 [UNCOVERED] 行, 摘要有 Uncovered 计数,
/// 全部通过时 Result 仍是 PASS, 退出码仍是 0
#[test]
fn check_lists_uncovered_files_without_failing() {
    let root = scratch("uncovered");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    put(&root, "config.json", b"{}\n");
    let sha = sha256_hex(payload);
    let manifest = format!(
        r#"{{"siblings":[
            {{"rfilename":"weights.bin","size":{},"lfs":{{"sha256":"{sha}","size":{}}}}},
            {{"rfilename":"config.json","size":3}}
        ]}}"#,
        payload.len(),
        payload.len()
    );
    let (port, server) = serve_manifest(&manifest);

    let out = Command::new(BIN)
        .args([
            "check",
            root.to_str().unwrap(),
            "demo/tiny",
            "--source",
            "hf",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();

    let report = stdout(&out);
    assert_eq!(code(&out), 0, "{report}");
    assert!(has_row(&report, "[PASS]", "weights.bin"), "{report}");
    assert!(has_row(&report, "[UNCOVERED]", "config.json"), "{report}");
    assert_eq!(summary(&report, "Files").as_deref(), Some("2"), "{report}");
    assert_eq!(summary(&report, "Passed").as_deref(), Some("1"), "{report}");
    assert_eq!(
        summary(&report, "Uncovered").as_deref(),
        Some("1"),
        "{report}"
    );
    assert_eq!(summary(&report, "Failed").as_deref(), Some("0"), "{report}");
    // 状态行给出覆盖范围: 通过/参与判定 以及未覆盖数
    assert!(
        stderr(&out).contains("check PASS 1/1, 1 uncovered, "),
        "{}",
        stderr(&out)
    );
    assert_eq!(
        summary(&report, "Result").as_deref(),
        Some("PASS"),
        "uncovered alone must not change the verdict:\n{report}"
    );
}

/// 只有 missing 时结论是 WARNING: 状态行不能写成 FAIL, 退出码仍是 1
#[test]
fn check_status_line_reports_warning_for_missing_only() {
    let root = scratch("warning-check");
    let manifest = format!(
        r#"{{"siblings":[{{"rfilename":"gone.bin","size":5,"lfs":{{"sha256":"{}","size":5}}}}]}}"#,
        "1".repeat(64)
    );
    let (port, server) = serve_manifest(&manifest);
    let out = Command::new(BIN)
        .args([
            "check",
            root.to_str().unwrap(),
            "demo/tiny",
            "--source",
            "hf",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();

    let report = stdout(&out);
    let err = stderr(&out);
    assert_eq!(code(&out), 1, "{report}{err}");
    assert_eq!(
        summary(&report, "Result").as_deref(),
        Some("WARNING"),
        "{report}"
    );
    assert!(
        err.contains("check WARNING missing 1, "),
        "status line must follow the verdict, not the exit code:\n{err}"
    );
}

/// 批量完成行同样标 WARNING, 不是 fail(1)
#[test]
fn batch_rows_report_warning_for_missing_only() {
    let a = model("warn-batch-a", None);
    let b = model("warn-batch-b", None);
    for root in [&a, &b] {
        assert_eq!(code(&run(&["generate", root.to_str().unwrap()])), 0);
    }
    std::fs::remove_file(a.join("a.bin")).unwrap();
    std::fs::remove_file(b.join("a.bin")).unwrap();

    let out = run(&["verify", a.to_str().unwrap(), b.to_str().unwrap()]);
    let err = stderr(&out);
    assert_eq!(code(&out), 1, "{}{err}", stdout(&out));
    assert!(
        err.contains("verify WARNING"),
        "batch rows must show the verdict:\n{err}"
    );
    assert!(!err.contains("fail(1)"), "warning is not a failure:\n{err}");
}

/// 同一目录重复给出只跑一次 (去重), --model 的显式 ID 不再靠位置参数猜
#[test]
fn duplicate_roots_run_once_and_model_option_is_unambiguous() {
    let root = scratch("dedupe-run");
    put(&root, "weights.bin", b"w\n");
    let manifest = format!(
        r#"{{"siblings":[{{"rfilename":"weights.bin","size":2,"lfs":{{"sha256":"{}","size":2}}}}]}}"#,
        sha256_hex(b"w\n")
    );
    let (port, server) = serve_manifest(&manifest);
    let path = root.to_str().unwrap().to_string();
    let out = Command::new(BIN)
        .args(["check", &path, &path, "--source", "hf"])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();

    let report = stdout(&out);
    assert_eq!(code(&out), 0, "{report}{}", stderr(&out));
    assert_eq!(
        report.matches("Result:").count(),
        1,
        "the same directory must run once:\n{report}"
    );
}

/// 老式位置参数模型 ID 仍可用, 但打一次弃用警告; --model 不打
#[test]
fn legacy_positional_model_id_warns_and_model_option_does_not() {
    let root = scratch("legacy-model");
    put(&root, "weights.bin", b"w\n");
    let modern_root = scratch("modern-model");
    put(&modern_root, "weights.bin", b"w\n");
    let manifest = format!(
        r#"{{"siblings":[{{"rfilename":"weights.bin","size":2,"lfs":{{"sha256":"{}","size":2}}}}]}}"#,
        sha256_hex(b"w\n")
    );
    let path = root.to_str().unwrap().to_string();

    let (port, server) = serve_manifest(&manifest);
    let legacy = Command::new(BIN)
        .args(["check", &path, "demo/tiny", "--source", "hf"])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    assert_eq!(code(&legacy), 0, "{}{}", stdout(&legacy), stderr(&legacy));
    assert!(
        stderr(&legacy).contains("the positional model id is deprecated"),
        "{}",
        stderr(&legacy)
    );

    let (port, server) = serve_manifest(&manifest);
    let modern = Command::new(BIN)
        .args([
            "check",
            modern_root.to_str().unwrap(),
            "--model",
            "demo/tiny",
            "--source",
            "hf",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    assert_eq!(code(&modern), 0, "{}{}", stdout(&modern), stderr(&modern));
    assert!(
        !stderr(&modern).contains("deprecated"),
        "{}",
        stderr(&modern)
    );
}

/// --model 只配单个目录; 与老式位置 ID 同时给是用法错误
#[test]
fn model_option_rejects_multiple_roots_and_double_giving() {
    let a = scratch("model-guard-a");
    let b = scratch("model-guard-b");
    let out = run(&[
        "check",
        a.to_str().unwrap(),
        b.to_str().unwrap(),
        "--model",
        "demo/tiny",
    ]);
    assert_eq!(code(&out), 3, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("single directory"),
        "{}",
        stderr(&out)
    );

    let out = run(&[
        "check",
        a.to_str().unwrap(),
        "demo/tiny",
        "--model",
        "demo/tiny",
    ]);
    assert_eq!(code(&out), 3, "{}", stderr(&out));
    assert!(stderr(&out).contains("not both"), "{}", stderr(&out));
}

/// 抓取时把上游 commit 记进记录; HF 的 sha 统一小写
#[test]
fn check_records_the_upstream_commit() {
    let root = scratch("commit-record");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    let sha = sha256_hex(payload);
    let manifest = format!(
        r#"{{"sha":"1589EBAAD349C28FA53EE02584FF0B48C1728522","siblings":[
            {{"rfilename":"weights.bin","size":{},"lfs":{{"sha256":"{sha}","size":{}}}}}
        ]}}"#,
        payload.len(),
        payload.len()
    );
    let (port, server) = serve_manifest(&manifest);

    let out = Command::new(BIN)
        .args([
            "check",
            root.to_str().unwrap(),
            "demo/tiny",
            "--source",
            "hf",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    assert_eq!(code(&out), 0, "{}", stderr(&out));

    let state = std::fs::read_to_string(root.join(".iCheck/official/official_hash.json")).unwrap();
    assert!(
        state.contains(r#""commit": "1589ebaad349c28fa53ee02584ff0b48c1728522""#),
        "{state}"
    );
}

/// 记录里的 commit 与上游不同, 但被跟踪文件逐字节一致: 只警告, 继续续跑
#[test]
fn a_moved_commit_warns_but_still_resumes() {
    let root = scratch("commit-moved");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    let sha = sha256_hex(payload);
    let record = format!(
        r#"{{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{{"platform":"huggingface","model_id":"demo/tiny","url":"u","commit":"{}"}},"files":[{{"name":"weights.bin","size":{},"revision":"","sha256":"{sha}","check":"pending"}}]}}"#,
        "a".repeat(40),
        payload.len()
    );
    put(
        &root,
        ".iCheck/official/official_hash.json",
        record.as_bytes(),
    );
    let manifest = format!(
        r#"{{"sha":"{}","siblings":[
            {{"rfilename":"weights.bin","size":{},"lfs":{{"sha256":"{sha}","size":{}}}}}
        ]}}"#,
        "b".repeat(40),
        payload.len(),
        payload.len()
    );
    let (port, server) = serve_manifest(&manifest);

    let out = Command::new(BIN)
        .args(["check", root.to_str().unwrap(), "--source", "hf"])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();

    let err = stderr(&out);
    assert_eq!(code(&out), 0, "{err}");
    assert!(
        err.contains(&format!(
            "upstream moved: demo/tiny: commit {} -> {}, tracked 0 changed, 0 added, 0 removed, uncovered 0 changed",
            "a".repeat(8),
            "b".repeat(8)
        )),
        "{err}"
    );
    // 续跑保留旧状态并接上当前 commit
    let state = std::fs::read_to_string(root.join(".iCheck/official/official_hash.json")).unwrap();
    assert!(
        state.contains(&format!(r#""commit": "{}""#, "b".repeat(40))),
        "{state}"
    );
    assert!(state.contains(r#""check": "pass""#), "{state}");
}

/// 被跟踪文件变了: 拒绝续跑, 错误里带上新旧 commit 供定位
#[test]
fn a_changed_file_reports_the_commit_range() {
    let root = scratch("commit-changed-file");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    let record = format!(
        r#"{{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{{"platform":"huggingface","model_id":"demo/tiny","url":"u","commit":"{}"}},"files":[{{"name":"weights.bin","size":{},"revision":"","sha256":"{}","check":"pending"}}]}}"#,
        "a".repeat(40),
        payload.len(),
        "0".repeat(64)
    );
    put(
        &root,
        ".iCheck/official/official_hash.json",
        record.as_bytes(),
    );
    let sha = sha256_hex(payload);
    let manifest = format!(
        r#"{{"sha":"{}","siblings":[
            {{"rfilename":"weights.bin","size":{},"lfs":{{"sha256":"{sha}","size":{}}}}}
        ]}}"#,
        "b".repeat(40),
        payload.len(),
        payload.len()
    );
    let (port, server) = serve_manifest(&manifest);

    let out = Command::new(BIN)
        .args(["check", root.to_str().unwrap(), "--source", "hf"])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();

    let err = stderr(&out);
    assert_eq!(code(&out), 3, "{err}");
    assert!(
        err.contains(&format!("(commit {} -> {})", "a".repeat(8), "b".repeat(8))),
        "{err}"
    );
}

/// 写一份 official_hash.json, 只填测试关心的字段
fn write_record(
    root: &Path,
    commit: Option<&str>,
    excludes: &[&str],
    files: &[(&str, u64, &str, &str)],
    uncovered: Option<&[(&str, u64, &str)]>,
) {
    let files: Vec<String> = files
        .iter()
        .map(|(name, size, sha, check)| {
            format!(
                r#"{{"name":"{name}","size":{size},"revision":"","sha256":"{sha}","check":"{check}"}}"#
            )
        })
        .collect();
    let excludes: Vec<String> = excludes.iter().map(|e| format!(r#""{e}""#)).collect();
    let commit = commit
        .map(|c| format!(r#","commit":"{c}""#))
        .unwrap_or_default();
    let uncovered = match uncovered {
        Some(u) => format!(
            r#","uncovered":[{}]"#,
            u.iter()
                .map(|(path, size, blob)| {
                    format!(r#"{{"path":"{path}","size":{size},"blob":"{blob}"}}"#)
                })
                .collect::<Vec<_>>()
                .join(",")
        ),
        None => String::new(),
    };
    let json = format!(
        r#"{{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{{"platform":"huggingface","model_id":"demo/tiny","url":"u"{commit}}},"excludes":[{}]{uncovered},"files":[{}]}}"#,
        excludes.join(","),
        files.join(",")
    );
    put(root, ".iCheck/official/official_hash.json", json.as_bytes());
}

/// 上游清单: tracked = (name, size, sha256), uncovered = (name, size, blobId)
fn manifest_json(
    commit: Option<&str>,
    tracked: &[(&str, u64, &str)],
    uncovered: &[(&str, u64, &str)],
) -> String {
    let siblings: Vec<String> = tracked
        .iter()
        .map(|(name, size, sha)| {
            format!(
                r#"{{"rfilename":"{name}","size":{size},"lfs":{{"sha256":"{sha}","size":{size}}}}}"#
            )
        })
        .chain(uncovered.iter().map(|(name, size, blob)| {
            format!(r#"{{"rfilename":"{name}","size":{size},"blobId":"{blob}"}}"#)
        }))
        .collect();
    let sha = commit
        .map(|c| format!(r#""sha":"{c}","#))
        .unwrap_or_default();
    format!(r#"{{{sha}"siblings":[{}]}}"#, siblings.join(","))
}

fn check_with_manifest(root: &Path, extra: &[&str], manifest: &str) -> Output {
    let (port, server) = serve_manifest(manifest);
    let out = Command::new(BIN)
        .args(["check", root.to_str().unwrap(), "--source", "hf"])
        .args(extra)
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    out
}

/// 警告: 摘要里有 model id 与计数, 名字最多 10 个并给出溢出指针
#[test]
fn upstream_warning_lists_counts_and_caps_names() {
    let root = scratch("warning-caps");
    let names: Vec<String> = (0..12).map(|i| format!("f{i}.bin")).collect();
    let zero = "0".repeat(64);
    let files: Vec<(&str, u64, &str, &str)> = names
        .iter()
        .map(|n| (n.as_str(), 1, zero.as_str(), "pass"))
        .collect();
    write_record(&root, Some(&"a".repeat(40)), &[], &files, None);

    let one = "1".repeat(64);
    let tracked: Vec<(&str, u64, &str)> = names
        .iter()
        .map(|n| (n.as_str(), 1, one.as_str()))
        .collect();
    let manifest = manifest_json(Some(&"b".repeat(40)), &tracked, &[]);

    let out = check_with_manifest(&root, &["-f"], &manifest);
    let err = stderr(&out);
    assert_eq!(code(&out), 1, "{err}");
    assert!(
        err.contains(&format!(
            "upstream moved: demo/tiny: commit {} -> {}, tracked 12 changed, 0 added, 0 removed, uncovered 0 changed",
            "a".repeat(8),
            "b".repeat(8)
        )),
        "{err}"
    );
    assert_eq!(err.matches("WARN:   changed f").count(), 10, "{err}");
    assert!(
        err.contains("... and 2 more (run --upstream-only for the full list)"),
        "{err}"
    );
}

/// 未覆盖条目的 blob 变了也算上游移动: 警告里能看见, 续跑照旧
#[test]
fn uncovered_blob_change_is_warned_and_still_resumes() {
    let root = scratch("uncovered-moved");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    let sha = sha256_hex(payload);
    write_record(
        &root,
        Some(&"a".repeat(40)),
        &[],
        &[("weights.bin", payload.len() as u64, &sha, "pending")],
        Some(&[("README.md", 5, "oldblob")]),
    );
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", payload.len() as u64, &sha)],
        &[("README.md", 5, "newblob")],
    );

    let out = check_with_manifest(&root, &[], &manifest);
    let err = stderr(&out);
    assert_eq!(code(&out), 0, "{err}");
    assert!(err.contains("uncovered 1 changed"), "{err}");
    assert!(err.contains("WARN:   changed README.md"), "{err}");
    let state = std::fs::read_to_string(root.join(".iCheck/official/official_hash.json")).unwrap();
    assert!(state.contains(r#""blob": "newblob""#), "{state}");
}

/// 钉了 --revision 就不警告: 那是用户自己选的旧快照; 记录接上新 revision
#[test]
fn revision_suppresses_the_movement_warning() {
    let root = scratch("revision-quiet");
    let payload = b"model-payload\n";
    put(&root, "weights.bin", payload);
    let sha = sha256_hex(payload);
    write_record(
        &root,
        Some(&"a".repeat(40)),
        &[],
        &[("weights.bin", payload.len() as u64, &sha, "pending")],
        None,
    );
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", payload.len() as u64, &sha)],
        &[],
    );

    let out = check_with_manifest(&root, &["--revision", "main"], &manifest);
    let err = stderr(&out);
    assert_eq!(code(&out), 0, "{err}");
    assert!(!err.contains("upstream moved"), "{err}");
    let state = std::fs::read_to_string(root.join(".iCheck/official/official_hash.json")).unwrap();
    assert!(
        state.contains(&format!(r#""commit": "{}""#, "b".repeat(40))),
        "{state}"
    );
    assert!(state.contains(r#""revision": "main""#), "{state}");
}

/// --upstream-only: 有移动时给全量清单, 退出 1, 不读本地文件
#[test]
fn upstream_only_reports_changed_without_hashing() {
    let root = scratch("upstream-only-changed");
    // 本地文件故意不存在: 报告不应碰它
    write_record(
        &root,
        Some(&"a".repeat(40)),
        &[],
        &[("weights.bin", 14, &"0".repeat(64), "pass")],
        Some(&[("README.md", 5, "oldblob")]),
    );
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", 14, &"0".repeat(64))],
        &[("README.md", 5, "newblob")],
    );

    let state_path = root.join(".iCheck/official/official_hash.json");
    let before = std::fs::read(&state_path).unwrap();
    let out = check_with_manifest(&root, &["--upstream-only"], &manifest);
    let report = stdout(&out);
    let err = stderr(&out);
    assert_eq!(code(&out), 1, "{report}{err}");
    assert_eq!(
        before,
        std::fs::read(&state_path).unwrap(),
        "--upstream-only must not rewrite the record"
    );
    assert!(report.is_ascii(), "{report}");
    assert!(report.contains("Upstream: demo/tiny"), "{report}");
    assert!(
        report.contains("Commit:   aaaaaaaa -> bbbbbbbb"),
        "{report}"
    );
    assert!(
        report.contains("Tracked:  0 changed, 0 added, 0 removed"),
        "{report}"
    );
    assert!(
        report.contains("Uncovered: 1 changed, 0 added, 0 removed"),
        "{report}"
    );
    assert!(report.contains("  changed README.md"), "{report}");
    assert!(report.contains("Status:   CHANGED"), "{report}");
    assert!(
        !report.contains("Model:"),
        "single root has no Model line:\n{report}"
    );
    assert!(!report.contains("Checking model"), "{report}");
    assert!(!err.contains("workers"), "{err}");
}

/// --upstream-only: 无移动给 UNCHANGED, 无记录给 BASELINE, 都退出 0
#[test]
fn upstream_only_reports_unchanged_and_baseline() {
    let clean = scratch("upstream-only-unchanged");
    write_record(
        &clean,
        Some(&"b".repeat(40)),
        &[],
        &[("weights.bin", 14, &"0".repeat(64), "pass")],
        Some(&[]),
    );
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", 14, &"0".repeat(64))],
        &[],
    );
    let out = check_with_manifest(&clean, &["--upstream-only"], &manifest);
    let report = stdout(&out);
    assert_eq!(code(&out), 0, "{report}{}", stderr(&out));
    assert!(report.contains("Commit:   bbbbbbbb"), "{report}");
    assert!(report.contains("Status:   UNCHANGED"), "{report}");

    let fresh = scratch("upstream-only-baseline");
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", 14, &"0".repeat(64))],
        &[("README.md", 5, "abc")],
    );
    let (port, server) = serve_manifest(&manifest);
    let out = Command::new(BIN)
        .args([
            "check",
            fresh.to_str().unwrap(),
            "--model",
            "demo/tiny",
            "--source",
            "hf",
            "--upstream-only",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    let report = stdout(&out);
    assert_eq!(code(&out), 0, "{report}{}", stderr(&out));
    assert!(report.contains("Tracked:  1 file"), "{report}");
    assert!(report.contains("Uncovered: 1 file"), "{report}");
    assert!(report.contains("Status:   BASELINE"), "{report}");
    assert!(
        !fresh.join(".iCheck").exists(),
        "--upstream-only must not create state directories"
    );
}

/// --upstream-only 批量: 每个模型一个块, 退出码取最差
#[test]
fn upstream_only_batch_reports_each_model() {
    let a = scratch("upstream-only-batch-a");
    let b = scratch("upstream-only-batch-b");
    for (root, commit) in [(&a, "a".repeat(40)), (&b, "b".repeat(40))] {
        write_record(
            root,
            Some(&commit),
            &[],
            &[("weights.bin", 14, &"0".repeat(64), "pass")],
            None,
        );
    }
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", 14, &"0".repeat(64))],
        &[],
    );
    let (port, server) = serve_manifest_n(&manifest, 2);
    let out = Command::new(BIN)
        .args([
            "check",
            a.to_str().unwrap(),
            b.to_str().unwrap(),
            "--source",
            "hf",
            "--upstream-only",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    server.join().unwrap();
    let report = stdout(&out);
    assert_eq!(code(&out), 1, "{report}{}", stderr(&out));
    assert_eq!(report.matches("Model:").count(), 2, "{report}");
    assert!(report.contains("Status:   CHANGED"), "{report}");
    assert!(report.contains("Status:   UNCHANGED"), "{report}");
}

/// --upstream-only 有旧记录时按记录里的排除清单过滤, 不一致时提示一行
#[test]
fn upstream_only_uses_the_recorded_exclude_list() {
    let root = scratch("upstream-only-exclude");
    write_record(
        &root,
        Some(&"a".repeat(40)),
        &["junk.bin"],
        &[("weights.bin", 14, &"0".repeat(64), "pass")],
        None,
    );
    put(&root, ".iCheck/exclude", b"other.bin\n");
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[
            ("weights.bin", 14, &"0".repeat(64)),
            ("junk.bin", 3, &"2".repeat(64)),
        ],
        &[],
    );

    let out = check_with_manifest(&root, &["--upstream-only"], &manifest);
    let report = stdout(&out);
    let err = stderr(&out);
    assert_eq!(code(&out), 1, "{report}{err}");
    assert!(
        err.contains("exclude list differs from the record, comparing with the recorded list"),
        "{err}"
    );
    assert!(!report.contains("junk.bin"), "{report}");
    assert!(
        report.contains("Tracked:  0 changed, 0 added, 0 removed"),
        "{report}"
    );
}

/// 旧记录没有 commit: 报告注明, 状态仍按 tracked 差异定
#[test]
fn upstream_only_handles_records_without_commit() {
    let root = scratch("upstream-only-legacy");
    write_record(
        &root,
        None,
        &[],
        &[("weights.bin", 14, &"0".repeat(64), "pass")],
        None,
    );
    let manifest = manifest_json(
        Some(&"b".repeat(40)),
        &[("weights.bin", 14, &"0".repeat(64))],
        &[],
    );

    let out = check_with_manifest(&root, &["--upstream-only"], &manifest);
    let report = stdout(&out);
    assert_eq!(code(&out), 0, "{report}{}", stderr(&out));
    assert!(
        report.contains("bbbbbbbb (record has no commit)"),
        "{report}"
    );
    assert!(report.contains("Uncovered: not recorded"), "{report}");
    assert!(report.contains("Status:   UNCHANGED"), "{report}");
}

/// --upstream-only 与 -g/-v/-f 组合都是用法错误
#[test]
fn upstream_only_rejects_combined_steps_and_force() {
    let root = scratch("upstream-only-reject");
    for flags in [
        &["-g", "--upstream-only"][..],
        &["-v", "--upstream-only"][..],
    ] {
        let mut args = flags.to_vec();
        args.push(root.to_str().unwrap());
        let out = run(&args);
        assert_eq!(code(&out), 3, "{}", stderr(&out));
        assert!(
            stderr(&out).contains("only applies to check"),
            "{}",
            stderr(&out)
        );
    }
    let out = run(&["check", root.to_str().unwrap(), "--upstream-only", "-f"]);
    assert_eq!(code(&out), 3, "{}", stderr(&out));
    assert!(
        stderr(&out).contains("does not apply to --upstream-only"),
        "{}",
        stderr(&out)
    );
}

/// 抓取失败: stdout 里是 ERROR 块, 退出 3
#[test]
fn upstream_only_fetch_error_is_exit_3() {
    let root = scratch("upstream-only-error");
    write_record(
        &root,
        Some(&"b".repeat(40)),
        &[],
        &[("weights.bin", 14, &"0".repeat(64), "pass")],
        None,
    );
    // 拿一个刚释放的端口: 连接会被拒绝
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let out = Command::new(BIN)
        .args([
            "check",
            root.to_str().unwrap(),
            "--source",
            "hf",
            "--upstream-only",
        ])
        .env("HF_ENDPOINT", format!("http://127.0.0.1:{port}"))
        .output()
        .expect("failed to run icheck");
    let report = stdout(&out);
    assert_eq!(code(&out), 3, "{report}{}", stderr(&out));
    assert!(report.contains("Status:   ERROR"), "{report}");
    assert!(stderr(&out).contains("ERROR:"), "{}", stderr(&out));
}

/// 帮助里能查到 --upstream-only
#[test]
fn help_lists_upstream_only() {
    let out = run(&["--help"]);
    assert_eq!(code(&out), 0);
    assert!(stdout(&out).contains("--upstream-only"), "{}", stdout(&out));
}

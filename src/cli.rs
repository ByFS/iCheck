use std::path::{Component, Path, PathBuf};

use crate::anchor;
use crate::error::{Error, Result};
use crate::jsonio;
use crate::official::OfficialHash;
use crate::upstream::Platform;

/// 模型根目录的标志: 有这个子目录就说明"当前目录是模型根, 或者它的子目录"
const MARKER: &str = ".iCheck";

/// 定位模型根
///
/// 显式给了路径就用它, 不做向上查找; 没给就从给定起点往上找带 `.iCheck` 的目录 ——
/// 这样在模型目录里, 或者在它的任何子目录里(比如 `inference/`)都能直接跑
///
/// 找不到就退回起点: `check` 本来就要在还没有 `.iCheck` 的目录上新建它
fn resolve_root_in(start: &Path, given: Option<&str>) -> Result<PathBuf> {
    if let Some(p) = given {
        let root = PathBuf::from(p);
        if !root.is_dir() {
            return Err(Error::Usage(format!(
                "no such directory: {}, the first argument is the model directory on disk",
                root.display()
            )));
        }
        return Ok(root);
    }

    if start.join(MARKER).is_dir() {
        return Ok(start.to_path_buf());
    }
    let mut dir = start;
    while let Some(parent) = dir.parent() {
        if parent.join(MARKER).is_dir() {
            return Ok(parent.to_path_buf());
        }
        dir = parent;
    }
    Ok(start.to_path_buf())
}

pub fn resolve_root(given: Option<&str>) -> Result<PathBuf> {
    let start = std::env::current_dir()?;
    resolve_root_in(&start, given)
}

/// check 需要的两个东西: 模型 ID 与来源
///
/// 官方记录里已经有就省掉; 没有就必须给, 而且报错要给一条能直接复制的完整命令
pub fn resolve_check(
    root: &Path,
    model_given: Option<&str>,
    source_given: Option<Platform>,
) -> Result<(String, Platform)> {
    // 只校验 .iCheck 的形状 (符号链接/非目录一律拒绝), 不创建任何目录;
    // 状态目录由第一次 save 建
    anchor::ensure_state_dirs(root)?;
    let state_path = anchor::official_path(root);
    let state: Option<OfficialHash> = jsonio::load(&state_path)?;
    let recorded = state
        .as_ref()
        .and_then(|s| Platform::parse(&s.source.platform));

    let source = match (source_given, recorded) {
        // 官方记录里写着来源, 命令行却给了另一个: 换来源必须先把记录清掉, 否则两边对不上
        (Some(given), Some(found)) if given != found => {
            return Err(Error::Usage(format!(
                "{} was built from {}, cannot switch to {}; delete it to start over",
                anchor::OFFICIAL_REL,
                found.display_name(),
                given.display_name()
            )));
        }
        (Some(given), _) => given,
        (None, Some(found)) => found,
        (None, None) => Platform::ModelScope,
    };

    let model_id = match (model_given, state.as_ref()) {
        (Some(given), _) => given.to_string(),
        (None, Some(s)) => s.source.model_id.clone(),
        (None, None) => {
            // 没有记录: 从路径最后两级推导; 组件不足两级给不出 author/model
            match model_id_from_path(root) {
                Some(id) => id,
                None => {
                    return Err(Error::Usage(format!(
                        "check needs <author>/<model>: {} does not look like <author>/<model>; pass the full path or the model id explicitly",
                        root.display()
                    )));
                }
            }
        }
    };

    Ok((model_id, source))
}
/// 从路径推导模型 ID: 取最后两级拼成 author/model
///
/// 组件不足两级 (如 `.` 或单段名) 给不出 author/model, 由调用方报错
/// 提示给完整路径或显式模型 ID; 路径是 shell 展开后的字面目录, 不含通配符
pub fn model_id_from_path(root: &Path) -> Option<String> {
    let tail: Vec<&str> = root
        .components()
        .rev()
        .filter_map(|c| match c {
            Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .take(2)
        .collect();
    match tail.as_slice() {
        [model, author] => Some(format!("{author}/{model}")),
        _ => None,
    }
}

/// 位置参数分类: 单模型(路径, 可选显式 ID)或多模型(全是存在的目录)
///
/// 第一个参数必须是存在的目录; 第二个参数不是目录且形如 author/model 时
/// 是老式显式 ID; 所有参数都是存在的目录时是多模型
pub fn classify_positionals(args: &[String]) -> Result<ClassifyResult> {
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut model_id: Option<String> = None;

    let mut it = args.iter();
    let Some(first) = it.next() else {
        // 没给路径: 用当前目录(含向上查找)作唯一的根
        let root = resolve_root(None)?;
        return Ok(ClassifyResult {
            roots: vec![root],
            model_id: None,
            model_from_positional: false,
        });
    };
    let first_path = PathBuf::from(first);
    if !first_path.is_dir() {
        return Err(Error::Usage(format!(
            "no such directory: {}, the first argument is the model directory on disk",
            first_path.display()
        )));
    }
    roots.push(first_path);

    for a in it {
        let p = PathBuf::from(a);
        if p.is_dir() {
            roots.push(p);
        } else if model_id.is_none() && looks_like_model_id(a) {
            // 老式显式 ID: 第二个参数不是目录且形如 author/model
            model_id = Some(a.clone());
        } else {
            return Err(Error::Usage(format!(
                "no such directory: {}, pass model directories, or one path plus a model id",
                p.display()
            )));
        }
    }

    // 同一目录可能被给出两次 (glob 与显式路径同时命中): 按规范路径去重,
    // 保持首次出现的顺序, 否则同一个模型会被跑两遍
    let mut seen = std::collections::HashSet::new();
    roots.retain(|p| {
        let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
        seen.insert(canon)
    });

    let model_from_positional = model_id.is_some();
    Ok(ClassifyResult {
        roots,
        model_id,
        model_from_positional,
    })
}

/// 模型 ID 的形状: author/model, 两个非空段
pub fn looks_like_model_id(s: &str) -> bool {
    let parts: Vec<&str> = s.split('/').collect();
    parts.len() == 2 && parts.iter().all(|p| !p.is_empty())
}

#[derive(Debug)]
pub struct ClassifyResult {
    /// 全部是存在的目录: 单模型一个元素, 多模型多个
    pub roots: Vec<PathBuf>,
    /// 老式显式模型 ID (仅单模型时有), 已弃用, 用 --model 代替
    pub model_id: Option<String>,
    /// model_id 是否来自位置参数: 用来打一次弃用警告
    pub model_from_positional: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("icheck-cli-{tag}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn marker(root: &Path) {
        fs::create_dir_all(root.join(MARKER)).unwrap();
    }

    fn write_state(root: &Path, platform: &str, model_id: &str) {
        marker(root);
        fs::create_dir_all(root.join(MARKER).join("official")).unwrap();
        let state = format!(
            r#"{{"tool":"icheck test","fetched_at":"2026-01-01T00:00:00+08:00","source":{{"platform":"{platform}","model_id":"{model_id}","url":"u"}},"files":[]}}"#
        );
        fs::write(root.join(MARKER).join("official/official_hash.json"), state).unwrap();
    }

    #[test]
    fn a_given_path_wins_and_is_never_searched_upwards() {
        let dir = scratch("given");
        let deep = dir.join("a/b/c");
        fs::create_dir_all(&deep).unwrap();
        marker(&dir);

        let got = resolve_root_in(&deep, Some(deep.to_str().unwrap())).unwrap();
        assert_eq!(got, deep);
    }

    #[test]
    fn a_missing_path_is_a_usage_error() {
        let dir = scratch("missing");
        let err = resolve_root_in(&dir, Some("no/such/dir")).unwrap_err();
        assert!(format!("{err}").contains("no such directory"), "{err}");
    }

    /// 在模型目录里: 当前目录本身就是根
    #[test]
    fn the_current_directory_can_be_the_root() {
        let dir = scratch("here");
        marker(&dir);
        assert_eq!(resolve_root_in(&dir, None).unwrap(), dir);
    }

    /// 在子目录里: 往上找
    #[test]
    fn finds_the_root_by_walking_up() {
        let dir = scratch("up");
        marker(&dir);
        let deep = dir.join("inference/examples");
        fs::create_dir_all(&deep).unwrap();

        assert_eq!(resolve_root_in(&deep, None).unwrap(), dir);
    }

    /// 往上找不到就退回起点: check 要在这里新建 .iCheck
    #[test]
    fn falls_back_to_the_start() {
        let dir = scratch("fallback");
        let deep = dir.join("x/y");
        fs::create_dir_all(&deep).unwrap();
        assert_eq!(resolve_root_in(&deep, None).unwrap(), deep);
    }

    #[test]
    fn reads_the_model_id_and_source_from_the_record() {
        let root = scratch("record");
        write_state(&root, "huggingface", "deepseek-ai/X");

        let (model, source) = resolve_check(&root, None, None).unwrap();
        assert_eq!(model, "deepseek-ai/X");
        assert_eq!(source, Platform::HuggingFace);
    }

    #[test]
    fn the_command_line_overrides_the_record() {
        let root = scratch("override");
        write_state(&root, "modelscope", "old/id");

        let (model, source) = resolve_check(&root, Some("new/id"), None).unwrap();
        assert_eq!(model, "new/id");
        assert_eq!(source, Platform::ModelScope);
    }

    /// 换来源必须先把官方记录清掉, 否则快照对不上
    #[test]
    fn switching_the_source_needs_a_clean_record() {
        let root = scratch("switch");
        write_state(&root, "modelscope", "a/b");

        let err = resolve_check(&root, None, Some(Platform::HuggingFace)).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("cannot switch"), "{msg}");
        assert!(
            msg.contains("ModelScope") && msg.contains("HuggingFace"),
            "{msg}"
        );
    }

    /// 首次校验无记录: 模型 ID 从路径最后两级推导, 不再要求显式给出
    #[test]
    fn the_first_check_derives_the_model_id() {
        let root = scratch("first").join("deepseek-ai/DeepSeek-V4.1-Flash");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("config.json"), b"{}").unwrap();

        let (model, source) = resolve_check(&root, None, None).unwrap();
        assert_eq!(model, "deepseek-ai/DeepSeek-V4.1-Flash");
        assert_eq!(source, Platform::ModelScope);
    }

    #[test]
    fn no_source_on_a_fresh_directory_defaults_to_modelscope() {
        let root = scratch("default");
        fs::create_dir_all(&root).unwrap();
        let (_, source) = resolve_check(&root, Some("a/b"), None).unwrap();
        assert_eq!(source, Platform::ModelScope);
    }

    /// 路径推导: 最后两级拼成 author/model; 组件不足两级给不出
    #[test]
    fn derives_the_model_id_from_the_path_tail() {
        let root = scratch("guess").join("deepseek-ai/DeepSeek-V4.1-Flash");
        fs::create_dir_all(&root).unwrap();

        assert_eq!(
            model_id_from_path(&root).as_deref(),
            Some("deepseek-ai/DeepSeek-V4.1-Flash")
        );
        // 单段路径: 组件不足两级, 给不出
        assert_eq!(model_id_from_path(Path::new("/models")).as_deref(), None);
        assert_eq!(model_id_from_path(Path::new(".")).as_deref(), None);
    }

    /// 位置参数分类: dir+dir 多模型; dir+非目录 author/model 显式 ID; 其他报错
    #[test]
    fn classifies_positional_arguments() {
        let base = scratch("classify");
        let d1 = base.join("deepseek-ai/A");
        let d2 = base.join("deepseek-ai/B");
        fs::create_dir_all(&d1).unwrap();
        fs::create_dir_all(&d2).unwrap();

        // 多模型: 全是存在的目录
        let args = vec![
            d1.to_str().unwrap().to_string(),
            d2.to_str().unwrap().to_string(),
        ];
        let r = classify_positionals(&args).unwrap();
        assert_eq!(r.roots, vec![d1.clone(), d2.clone()]);
        assert!(r.model_id.is_none());

        // 单模型 + 老式显式 ID
        let args = vec![d1.to_str().unwrap().to_string(), "demo/tiny".to_string()];
        let r = classify_positionals(&args).unwrap();
        assert_eq!(r.roots, vec![d1.clone()]);
        assert_eq!(r.model_id.as_deref(), Some("demo/tiny"));

        // 第二个位置参数既不是目录也不像 ID: 报错
        let args = vec![d1.to_str().unwrap().to_string(), "not-an-id".to_string()];
        let err = classify_positionals(&args).unwrap_err();
        assert!(format!("{err}").contains("no such directory"), "{err}");

        // 首参不是目录: 报错
        let args = vec!["/no/such/dir".to_string()];
        let err = classify_positionals(&args).unwrap_err();
        assert!(format!("{err}").contains("no such directory"), "{err}");
    }

    /// 首次 check 无记录时模型 ID 从路径推导: 解析优先级的第三层
    #[test]
    fn derives_the_id_when_there_is_no_record() {
        let root = scratch("derive-check").join("deepseek-ai/X");
        fs::create_dir_all(&root).unwrap();

        let (model, _) = resolve_check(&root, None, None).unwrap();
        assert_eq!(model, "deepseek-ai/X");
    }

    /// 组合标志: 有 check 时 rest 整体归 check, generate 拿 force, verify 不接
    #[test]
    fn flag_split_gives_check_the_whole_rest() {
        // -cgv <path> <model> --source ms -f
        let args: Vec<String> = ["-cgv", "/m", "demo/tiny", "--source", "ms", "-f"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let plan = crate::parse_flags(&args).unwrap();
        assert!(plan.check && plan.generate && plan.verify);
        // rest 原样含全部参数, check 步自己消化它们
        assert_eq!(plan.rest, ["/m", "demo/tiny", "--source", "ms", "-f"]);
        assert!(crate::split_force(&plan));
    }

    /// 组合标志: -cg 时模型 ID 与 --revision 归 check, generate 只继承 force
    #[test]
    fn flag_split_generate_inherits_only_the_force() {
        let args: Vec<String> = ["-cg", "/m", "demo/tiny", "--revision", "v1"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let plan = crate::parse_flags(&args).unwrap();
        assert!(plan.check && plan.generate && !plan.verify);
        assert_eq!(plan.rest, ["/m", "demo/tiny", "--revision", "v1"]);
        assert!(!crate::split_force(&plan));
    }

    /// 组合标志: 无 check 时 -f 只到 generate
    #[test]
    fn flag_split_without_check_keeps_f_out_of_verify() {
        let args: Vec<String> = ["-gv", "/m", "-f"].iter().map(|s| s.to_string()).collect();
        let plan = crate::parse_flags(&args).unwrap();
        assert!(!plan.check && plan.generate && plan.verify);
        assert_eq!(plan.rest, ["/m", "-f"]);
        assert!(crate::split_force(&plan));
    }

    /// 只写 -v: rest 按 verify 语义走, 单元层只验证解析不炸, 拒收 -f 在 e2e 钉
    #[test]
    fn flag_split_lone_verify_parses() {
        let args: Vec<String> = ["-v", "/m"].iter().map(|s| s.to_string()).collect();
        let plan = crate::parse_flags(&args).unwrap();
        assert!(!plan.check && !plan.generate && plan.verify);
        assert_eq!(plan.rest, ["/m"]);
    }

    /// 同一个目录给两次按一次算: 否则同一个模型跑两遍, 第二次还会撞已完成守卫
    #[test]
    fn duplicate_roots_collapse_to_one() {
        let a = scratch("dedupe-a");
        let b = scratch("dedupe-a"); // 同一路径的另一种写法
        let rel = a.file_name().unwrap().to_str().unwrap().to_string();
        let parent = a.parent().unwrap();
        let args = vec![
            a.to_str().unwrap().to_string(),
            format!("{}/{}", parent.display(), rel),
        ];
        let r = classify_positionals(&args).unwrap();
        assert_eq!(r.roots.len(), 1, "{:?}", r.roots);
        let _ = b;
    }

    /// --model 选项本身校验形状; 位置参数的老式 ID 只标记为弃用来源
    #[test]
    fn model_option_and_legacy_positional_are_distinguishable() {
        let dir = scratch("model-opt");
        let args = vec![
            "--model".to_string(),
            "a/b".to_string(),
            dir.display().to_string(),
        ];
        let parsed = crate::check_args(&args).unwrap();
        assert_eq!(parsed.model.as_deref(), Some("a/b"));
        let r = classify_positionals(&parsed.positional).unwrap();
        assert!(!r.model_from_positional);

        let legacy = vec![dir.display().to_string(), "a/b".to_string()];
        let parsed = crate::check_args(&legacy).unwrap();
        let r = classify_positionals(&parsed.positional).unwrap();
        assert_eq!(r.model_id.as_deref(), Some("a/b"));
        assert!(r.model_from_positional);
    }

    /// --model 形状不对时不触网直接报用法
    #[test]
    fn model_option_rejects_a_non_id() {
        let args = vec!["--model".to_string(), "bare".to_string()];
        let err = crate::check_args(&args).unwrap_err();
        assert!(format!("{err}").contains("<author>/<model>"), "{err}");
    }
}

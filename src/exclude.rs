//! 两级排除机制: 内置清单 + 用户自定义清单
//!
//! - check 用它过滤上游清单条目, 让被排除的文件不进 official_hash 基线
//! - verify 用它把本地多出的文件从 ADDED 判定里摘掉
//! - generate 不感知它: 排除条目不在基线里, 自然不会被锚定
//!
//! 匹配语义 (与 gitignore 的子集, 不支持 `**` 与取反):
//! - 模式不含 `/`: 匹配任意层级的单个路径组件 (文件名或目录名)
//! - 模式含 `/`: 从模型根起逐组件匹配
//! - `*` 在组件内匹配任意字符 (不含 `/`), 不跨目录
//! - 匹配到目录组件即排除整个子树

use std::path::Path;

use crate::error::Result;

/// 内置排除: 下载工具落下的本地元数据与系统垃圾文件
///
/// 用户清单之外的兜底层, 两层叠加生效
pub const DEFAULT_IGNORES: &[&str] = &[
    ".msc",
    ".mv",
    ".DS_Store",
    "Thumbs.db",
    ".Spotlight-V100",
    "desktop.ini",
    "__MACOSX",
];

/// 用户自定义清单的位置: <模型根>/.iCheck/exclude
pub const EXCLUDE_FILE: &str = ".iCheck/exclude";

/// 读用户自定义清单: 每行一个模式
///
/// `#` 开头是注释, 空行忽略, 行尾空白裁剪; 文件不存在返回空列表
pub fn load(root: &Path) -> Result<Vec<String>> {
    crate::anchor::ensure_state_dirs(root)?;
    let path = root.join(EXCLUDE_FILE);
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    Ok(text
        .lines()
        // 行首行尾空白都裁掉: 模式开头留空格只会悄悄错配
        .map(str::trim)
        // 尾部 / 剥掉: `docs/` 是 gitignore 式目录写法, 留着会带出空尾组件永远失配
        .map(|l| l.trim_end_matches('/'))
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.to_string())
        .collect())
}

/// 一个仓库相对路径是否命中排除清单
///
/// 路径用 `/` 分隔 (与锚点/上游清单同口径); 模式匹配目录组件即整棵子树排除
pub fn is_excluded(rel: &str, patterns: &[String]) -> bool {
    let comps: Vec<&str> = rel.split('/').collect();
    for p in patterns {
        let p_comps: Vec<&str> = p.split('/').collect();
        // 不含 / 的模式: 任意层级的单个组件
        // 含 / 的模式: 从根起逐组件对齐
        let anchored = p.contains('/');
        if matches_at(&comps, 0, &p_comps, 0, anchored) {
            return true;
        }
    }
    false
}

/// comps 从 c 开始的路径, 是否被 p_comps 从 pp 开始的模式命中
///
/// anchored=false 时只比对一段 (该段可在路径任意层级), 否则整段从 c 起对齐
/// 前缀命中即子树排除, 但仅限字面目录段: 尾段是通配时不向下伸 (与 gitignore 一致,
/// `a/*` 不匹配 `a/b/c`, `sub/logs` 匹配 `sub/logs/x`)
fn matches_at(comps: &[&str], c: usize, p_comps: &[&str], pp: usize, anchored: bool) -> bool {
    // 模式走完: 前缀命中; 剩余路径在通配尾段之下, 不算命中
    if pp == p_comps.len() {
        return c == comps.len() || !is_glob(p_comps[p_comps.len() - 1]);
    }
    // 路径先走完而模式没走完: 这条对齐不成立
    if c == comps.len() {
        return false;
    }
    // 子树判定: 模式剩余段是单段目录名时, 对路径每一层都试一次
    if !anchored && p_comps.len() == 1 {
        // 从第 c 层起逐层试单段目录名: 任意一层命中即排除
        return comps[c..]
            .iter()
            .any(|comp| glob_component(p_comps[0], comp));
    }
    // 当前段对上, 剩余段递归
    if !glob_component(p_comps[pp], comps[c]) {
        return false;
    }
    matches_at(comps, c + 1, p_comps, pp + 1, anchored)
}

/// 一个模式段是否含通配字符
fn is_glob(seg: &str) -> bool {
    seg.contains('*') || seg.contains('?')
}

/// 单个组件内的通配: 只支持 `*` 与 `?`, 不跨 `/`
fn glob_component(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (None, 0usize);

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ti;
            pi += 1;
        } else if let Some(s) = star {
            pi = s + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pats(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn bare_pattern_matches_at_any_depth() {
        let p = pats(&["desktop.ini"]);
        assert!(is_excluded("desktop.ini", &p));
        assert!(is_excluded("sub/desktop.ini", &p));
        assert!(is_excluded("a/b/c/desktop.ini", &p));
        assert!(!is_excluded("other.ini", &p));
    }

    #[test]
    fn slashed_pattern_matches_component_wise() {
        let p = pats(&["sub/*.tmp"]);
        assert!(is_excluded("sub/x.tmp", &p));
        // * 只在组件内, 不跨 /: 跨层的路径不再对齐
        assert!(!is_excluded("sub/many/deep.tmp", &p));
        assert!(!is_excluded("top/sub/x.tmp", &p));
    }

    #[test]
    fn star_does_not_cross_slash() {
        let p = pats(&["*.log"]);
        assert!(is_excluded("run.log", &p));
        assert!(is_excluded("d/run.log", &p));
        // 命中的组件被当作目录, 整棵子树排除 (与 gitignore 同语义)
        assert!(is_excluded("a/b.log/c", &p));

        let p2 = pats(&["a/*"]);
        assert!(is_excluded("a/b", &p2));
        assert!(!is_excluded("a/b/c", &p2));
    }

    #[test]
    fn directory_pattern_excludes_the_subtree() {
        let p = pats(&["__MACOSX"]);
        assert!(is_excluded("__MACOSX/whatever.bin", &p));
        assert!(is_excluded("__MACOSX", &p));

        let p2 = pats(&["logs"]);
        assert!(is_excluded("logs/a.txt", &p2));
        assert!(is_excluded("deep/logs/a.txt", &p2));
        assert!(!is_excluded("log/a.txt", &p2));
    }

    #[test]
    fn deep_directory_pattern_aligns_from_root() {
        let p = pats(&["sub/logs"]);
        assert!(is_excluded("sub/logs/x", &p));
        assert!(is_excluded("sub/logs", &p));
        assert!(!is_excluded("other/logs/x", &p));
        assert!(!is_excluded("sub/logs2/x", &p));
    }

    #[test]
    fn no_match_when_path_shorter_than_pattern() {
        let p = pats(&["a/b/c"]);
        assert!(!is_excluded("a/b", &p));
    }

    #[test]
    fn load_skips_comments_and_blank_lines() {
        let dir = std::env::temp_dir().join("icheck-exclude-load");
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(EXCLUDE_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(
            &file,
            "# comment\n\n  .msc  \n*.log\n\t\n# trailing comment\n",
        )
        .unwrap();
        let got = load(&dir).unwrap();
        assert_eq!(got, vec![".msc".to_string(), "*.log".to_string()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `docs/` 这类 gitignore 式目录写法: 尾部 / 剥掉后按目录模式生效
    #[test]
    fn load_strips_trailing_slashes() {
        let dir = std::env::temp_dir().join("icheck-exclude-slash");
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join(EXCLUDE_FILE);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "docs/\nsub/logs//\nplain\n").unwrap();
        let got = load(&dir).unwrap();
        assert_eq!(got, vec!["docs", "sub/logs", "plain"]);
        // 剥掉后真的能匹配子树
        assert!(is_excluded("docs/a.txt", &got));
        assert!(is_excluded("sub/logs/x", &got));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_returns_empty_when_file_missing() {
        let dir = std::env::temp_dir().join("icheck-exclude-missing");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(load(&dir).unwrap(), Vec::<String>::new());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn default_ignores_cover_download_and_os_litter() {
        let p = pats(DEFAULT_IGNORES);
        assert!(is_excluded(".msc", &p));
        assert!(is_excluded("model/.mv", &p));
        assert!(is_excluded(".DS_Store", &p));
        assert!(is_excluded("__MACOSX/pkg/inner", &p));
    }
}

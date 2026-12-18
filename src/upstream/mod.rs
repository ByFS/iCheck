pub mod http;
pub mod huggingface;
pub mod modelscope;

use crate::error::{Error, Result};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Platform {
    ModelScope,
    HuggingFace,
}

impl Platform {
    pub fn parse(s: &str) -> Option<Platform> {
        match s {
            "ms" | "modelscope" => Some(Platform::ModelScope),
            "hf" | "huggingface" => Some(Platform::HuggingFace),
            _ => None,
        }
    }

    /// 落进 official_hash 的 source.platform
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::ModelScope => "modelscope",
            Platform::HuggingFace => "huggingface",
        }
    }

    /// 给用户看的名字, 用于 INFO: Source: 那一行
    pub fn display_name(self) -> &'static str {
        match self {
            Platform::ModelScope => "ModelScope",
            Platform::HuggingFace => "HuggingFace",
        }
    }

    /// 从落盘的 source.platform 反查显示名, 认不出来就原样返回
    pub fn display_for(platform: &str) -> &str {
        match platform {
            "modelscope" => "ModelScope",
            "huggingface" => "HuggingFace",
            other => other,
        }
    }

    /// 未设端点覆盖时的基地址
    pub fn default_base(self) -> &'static str {
        match self {
            Platform::ModelScope => "https://www.modelscope.cn",
            Platform::HuggingFace => "https://huggingface.co",
        }
    }

    /// 生效的基地址: 可被 MODELSCOPE_ENDPOINT / HF_ENDPOINT 覆盖
    pub fn base_url(self) -> Result<String> {
        match self {
            Platform::ModelScope => endpoint("MODELSCOPE_ENDPOINT", self.default_base()),
            Platform::HuggingFace => endpoint("HF_ENDPOINT", self.default_base()),
        }
    }

    /// 落进 official_hash 的 source.url, 仅溯源
    ///
    /// 基地址可被端点覆盖环境变量改写; 非法值在 fetch 阶段已报错,
    /// 这里保底退回默认值, 维持给调用方的无错签名
    pub fn page_url(self, model_id: &str) -> String {
        let base = self
            .base_url()
            .unwrap_or_else(|_| self.default_base().to_string());
        format!("{base}/{model_id}")
    }
}

/// fetch 开工前解析基地址: 非默认时打一行 INFO, 让镜像与覆盖可见
///
/// 代理不在这里: 由 ureq 的 proxy-from-env 特性按环境变量自行生效
pub fn resolved_base(platform: Platform) -> Result<String> {
    let base = platform.base_url()?;
    if base != platform.default_base() {
        crate::info!("Endpoint: {base}");
    }
    Ok(base)
}

/// 端点覆盖环境变量: 空值与空白视为未设置, 否则必须是以 http(s) 开头的地址
///
/// 尾部 `/` 去掉; 非法值报 Usage, 消息带上变量名与取值
fn endpoint(env: &str, default: &str) -> Result<String> {
    normalize_endpoint(std::env::var(env).ok().as_deref(), env, default)
}

fn normalize_endpoint(raw: Option<&str>, env: &str, default: &str) -> Result<String> {
    let Some(v) = raw.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(default.to_string());
    };
    // scheme 必须是 http/https, 且 :// 后面得有主机名, `https://` 与 `https:///x` 都不收
    let authority = v
        .split_once("://")
        .map(|(_, rest)| rest.split('/').next().unwrap_or_default())
        .unwrap_or_default();
    if !(v.starts_with("http://") || v.starts_with("https://")) || authority.is_empty() {
        return Err(Error::Usage(format!(
            "{env} must be an http(s) URL like https://mirror.example.com, got: {v}"
        )));
    }
    Ok(v.trim_end_matches('/').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 端点覆盖: 未设置与空白都当作未设置
    #[test]
    fn endpoint_defaults_when_unset_or_blank() {
        assert_eq!(
            normalize_endpoint(None, "HF_ENDPOINT", "https://huggingface.co").unwrap(),
            "https://huggingface.co"
        );
        assert_eq!(
            normalize_endpoint(Some("   "), "HF_ENDPOINT", "https://huggingface.co").unwrap(),
            "https://huggingface.co"
        );
    }

    /// 端点覆盖: 尾部 / 一律去掉
    #[test]
    fn endpoint_strips_trailing_slashes() {
        assert_eq!(
            normalize_endpoint(Some("https://hf-mirror.com/"), "HF_ENDPOINT", "x").unwrap(),
            "https://hf-mirror.com"
        );
        assert_eq!(
            normalize_endpoint(Some("http://mirror:8080///"), "HF_ENDPOINT", "x").unwrap(),
            "http://mirror:8080"
        );
    }

    /// 端点覆盖: 非 http(s) 与空主机一律拒绝, 报 Usage 并带上变量名
    #[test]
    fn endpoint_rejects_invalid_values() {
        for bad in [
            "ftp://mirror",
            "mirror.example.com",
            "https://",
            "https:///path",
        ] {
            let err = normalize_endpoint(Some(bad), "HF_ENDPOINT", "x").unwrap_err();
            assert!(matches!(err, Error::Usage(_)), "{bad}");
        }
    }

    /// 钉住 ureq 的 socks-proxy 特性已启用: socks5 代理串要能解析
    /// 代理来自环境变量, 由 ureq 的 proxy-from-env 特性读取, 这里只钉编译特性
    #[test]
    fn socks5_proxy_urls_parse_with_the_feature() {
        assert!(ureq::Proxy::new("socks5://127.0.0.1:1080").is_ok());
    }
}

/// 适配器对外的规范化条目平台特有的字段名在各自模块里消化掉
#[derive(Clone, Debug)]
pub struct Entry {
    /// 仓库相对路径, POSIX 分隔符, 含子目录
    pub name: String,
    /// 上游报的内容字节数
    pub size: u64,
    /// 该文件最后一次修改的 commitModelScope 有, 其它平台可能为空
    pub revision: String,
    /// 内容 SHA-256, 小写 64 hex
    pub sha256: String,
}

/// 上游没给内容哈希 (或大小) 的条目: 没有可校验的内容哈希, 只能用 blob 指纹做变更检测
#[derive(Clone, Debug)]
pub struct Uncovered {
    /// 仓库相对路径, POSIX 分隔符, 含子目录
    pub path: String,
    /// 上游报的字节数; 上游没给 size 时为 0 (HF 的个别条目)
    pub size: u64,
    /// git blob 的 SHA-1 (HF 的 blobId); 上游不给时为 None
    pub blob: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Manifest {
    /// 上游仓库 HEAD 的 commit; 平台不给时为 None (ModelScope 只在逐文件 revision 上给)
    pub commit: Option<String>,
    /// 抓取时调用方指定的 revision (分支或 commit); 未指定时为 None
    pub revision: Option<String>,
    pub entries: Vec<Entry>,
    /// 上游没给内容 SHA-256 或大小的条目, 这些文件不进基准
    ///
    /// 保留路径/大小/blob 指纹而不是只留个数: 记录层据此计算未覆盖文件的变更,
    /// 报告也要逐行列出哪些文件没被官方校验覆盖, 用户才能判断这次 PASS 的范围有多大
    ///
    /// ModelScope 上这个数实测是 0, HuggingFace 上会是三分之一到一半 —— 差别太大,
    /// 所以它必须能被看见, 不能只藏在 --debug 里
    pub uncovered: Vec<Uncovered>,
}

impl Manifest {
    /// 未覆盖条目数
    pub fn uncovered(&self) -> usize {
        self.uncovered.len()
    }
}

pub fn fetch(platform: Platform, model_id: &str, revision: Option<&str>) -> Result<Manifest> {
    let mut manifest = match platform {
        Platform::ModelScope => modelscope::fetch(model_id, revision)?,
        Platform::HuggingFace => huggingface::fetch(model_id, revision)?,
    };
    // 只有调用方真的钉了 revision 才记; 平台默认分支不落盘
    manifest.revision = revision.map(str::to_string);
    Ok(manifest)
}

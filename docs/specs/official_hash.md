---
created: 2026-09-26T15:55:00+08:00
updated: 2026-12-18T16:18:23+08:00
---

# official_hash

- 只存放上游 API 可以获取的 Hash
- 上游 API 获取不到的不应该出现在结构里
- 不应该出现 null 字段
- 1.x 兼容承诺: 新增字段一律可选, 已有字段的名称与语义不变; 读取器忽略未知字段, 旧记录始终可读
- `source.commit` 是抓取时所请求 revision 的 HEAD commit (HuggingFace 的 `sha`; ModelScope 不暴露仓库级 commit, 字段缺省, 其逐文件 `files[].revision` 已带 commit); 存完整 commit, 日志与报告只显示前 8 位
- `source.commit` 回答"这份记录基于上游哪一版": 上游移动时 check 打警告, 续跑被拒时错误里也带新旧 commit
- `source.revision` 可选, 仅当用户显式传 `--revision` 时写入, 记录钉住的分支名或 commit
- `uncovered` 数组, 记上游未给内容哈希的文件; 只做变更指纹, 永不参与完整性校验与 Result; 新建记录总是包含该字段 (没有命中时为空数组), 只有旧记录缺省, 缺省表示跳过未覆盖 diff

示例数据

```json
{
    "tool": "icheck 0.1.0",
    "fetched_at": "2026-09-24T17:20:00Z",
    "source": {
        "platform": "huggingface",
        "model_id": "deepseek-ai/DeepSeek-V4.1-Flash-1214",
        "url": "https://huggingface.co/deepseek-ai/DeepSeek-V4.1-Flash-1214",
        "commit": "1589ebaad349c28fa53ee02584ff0b48c1728522"
    },
    "excludes": [
        "logs",
        "*.tmp"
    ],
    "uncovered": [
        {
            "path": "config.json",
            "size": 704,
            "blob": "3b18e512dba79e4c8300dd08aeb37f8e728b8dad"
        },
        {
            "path": "README.md",
            "size": 2120
        }
    ],
    "files": [
        {
            "name": "model.safetensors.index.json",
            "size": 7470294,
            "revision": "",
            "sha256": "74b0686a3d2891980d5e303251b075a3bccae2c2ff650747db2620a649b98fa8",
            "check": "pass"
        },
        {
            "name": "model-00001-of-00048.safetensors",
            "size": 970533624,
            "revision": "",
            "sha256": "886aebdafa08cc27bbae2165ed35bdfe0de9370bf88c1411283c155c6ae4ff89",
            "check": "pass"
        }
    ]
}
```

## source

### commit

- 抓取时所请求 revision 的 HEAD commit (HuggingFace 的 `sha`), 完整哈希落盘, 日志与报告只显示前 8 位
- ModelScope 不暴露仓库级 commit, 字段缺省 (不写 null); 其逐文件 `files[].revision` 仍带文件级 commit
- 与 `files[].revision` 不同: 后者是**单个文件最后一次被修改的 commit**, 前者是仓库层面的版本锚

### revision

- 仅当用户显式传 `--revision` 时写入, 原样记录钉住的分支名或 commit (不做规范化)
- 没传时字段缺省 (不写 null), 平台默认分支不落盘
- 用途: 说明"commit 未警告是因为钉住是故意的", 也便于排查这条记录对应哪次请求

## uncovered

上游未给内容哈希的文件清单 (典型是 HuggingFace 的非 LFS 文件), 只做变更指纹:

- 条目形态 `{ path, size, blob? }`; `blob` 是平台给的 git blob SHA-1, 用于判断内容有没有变, **不是内容哈希**, 永远不能当 sha256 用
- 平台不给 `blob` 时字段缺省; 新建记录总是写该字段 (没有未覆盖文件时为空数组); 旧记录缺整个 `uncovered` 字段时跳过未覆盖 diff (兼容)
- 这些文件不进 `files[]`, 不进 verify, 锚点与 Result; 变更计数 (changed / added / removed) 只出现在 check 警告与 `--upstream-only` 报告里

## excludes

字符串数组, 建立本条基线时生效的**自定义**排除模式 (`.iCheck/exclude` 的原样内容), 不含内置清单; 与 `files[].check` 一样, 本字段是**本工具写入的本地状态**, 不是上游数据

- 用途只有一个: 一致性检查, `check` 重跑时拿它与当前 `.iCheck/exclude` 比对, 不一致且未加 `-f` 时在 fetch 前拒绝
- 旧记录缺该字段时按空数组处理 (`#[serde(default)]`)
- 模式语义与生效范围见 [cli](../cli.md) 排除清单

## files

### check

| 值 | 含义 |
| --- | --- |
| `pending` | 上游哈希已获取, 本地尚未校验 |
| `pass` | 本地 SHA-256 与上游一致 |
| `fail` | 本地大小或 SHA-256 与上游不一致 |
| `missing` | 上游清单里有, 本地目录中不存在 |
| `unreadable` | 本地存在但读不了(权限 / IO 错误 / 不是普通文件) |

`pending` 是唯一未判定的状态, 其余都是终态

上游未给内容哈希的文件 (HuggingFace 上常见) **不写进 `files[]`**: 它们没有可比对的基准, 只出现在 check 报告里 (`[UNCOVERED]` 行与 `Uncovered` 计数), 不参与判定, 也不影响续跑与快照比对; 其中平台给了 `blobId` 的会记入 `uncovered[]` 做变更检测 (见上), 仍然不进 `files[]`

"文件已校验完成" 定义为**不存在 `pending` 条目**, `check` 据此区分上次是中断还是已跑完:
中断则续跑(跳过已 `pass` 且本地大小未变的); 已跑完则先提示退出, 加 `-f` / `--force` 才全量重验

本字段是**本工具写入的本地状态**, 不是上游数据

### revision

`files[].revision` 是**该文件最后一次被修改的 commit**, 不是仓库 revision, 实测同一个仓库 89 个文件有 13 个不同取值

它的用途只有一个: FAIL 定位时判断"这个文件上游后来有没有被重新上传过"

快照的身份由哈希清单本身承担, 不需要 revision 参与, 取不到该字段的上游实现可以省略它

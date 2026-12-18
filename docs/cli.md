## 基本用法

```bash
./icheck <command> [<dir>...]      # 单步命令形态
./icheck -cgv [<dir>...]           # 组合标志形态
```

command

| 参数       | 介绍                         |
| ---------- | ---------------------------- |
| `check`    | 获取官方 Hash 并校验本地模型 |
| `generate` | 根据本地模型生成锚点 Hash    |
| `verify`   | 根据锚点 Hash 校验本地模型   |

命令名有首字母别名: `c` = check, `g` = generate, `v` = verify

省略 `<dir>` 时用当前目录, 并向上找最近的含 `.iCheck` 的目录; `check` 的模型 ID 按优先级解析: `--model` > `.iCheck/official/official_hash.json` 里的记录 > 路径最后两级推导 (`/data/models/deepseek-ai/DeepSeek-V4.1-Flash` 推出 `deepseek-ai/DeepSeek-V4.1-Flash`), 路径不足两级时报错要求给完整路径或 `--model`

### 组合标志与多模型

`-c` / `-g` / `-v` 与 `--check` / `--generate` / `--verify` 选择要跑的步骤, 任意组合 (`-c`, `-cg`, `-cgv`, `--check --verify` 都合法), 与子命令形态互斥, 无论怎么写, 固定按 check → generate → verify 顺序执行 (语义依赖: generate 读 check 的产物, verify 读 generate 的产物); 单个模型内首个非 0 退出码即短路, 后续步骤不再跑

参数分派: 有 check 在场时整行剩余参数归 check (目录, 显式 ID, `--source`, `--revision`, `-f`), generate 复用同一批根目录与 `-f`, verify 只用根目录不收选项; 没有 check 时 rest 里只认目录与 `-f` (归 generate), 出现 `--source` / `--revision` 直接报未知选项

注意 `-v` 现在是 verify 步标志; 查看版本改用 `-V` / `--version` (`-h` / `--help` 不变)

```bash
# 一条命令走完 check + generate + verify
./icheck -cgv /data/models/deepseek-ai/DeepSeek-V4.1-Flash --source ms

# 只重锚点并巡检, 不碰官方校验
./icheck -gv /data/models/deepseek-ai/DeepSeek-V4.1-Flash
```

多模型: 位置参数里每个存在的目录都是一个模型, 同一套步骤逐个跑, 模型之间互不影响 — 校验失败与单模型的硬错误 (无锚点 / 无记录 / 上游故障, 计为该模型的退出码 3) 都不挡后续模型, 每个模型照常输出自己的结果 (批量精简与总表见输出约定), 全部跑完后整体退出码取最差的一个 (0 < 1 < 2 < 3); 只有命令级错误 (选项解析与用法, 如未知选项, 首参不是目录) 在循环开始前中止, 一个模型都不跑, 通配符由 shell 展开, 程序本身不做 glob

```bash
# 整层目录一起巡检, 谁坏了看各自的报告, 退出码是最差的那个
./icheck -v /data/models/deepseek-ai/*
echo $?

INFO: Root: /data/models/deepseek-ai/DeepSeek-V3
...
INFO: Root: /data/models/deepseek-ai/DeepSeek-V4.1-Flash
...
```

模型 ID 用 `--model <author>/<model>` 显式给出, 只配单个目录 (多目录同时给 `--model` 报用法错误); 老式的第二位置参数写法仍然可用, 但会打一条弃用警告, 与 `--model` 同时给出直接报错; 既不是目录也不像 ID 的参数同样报错; 同一个目录在位置参数里重复出现时按一次算

### 排除清单

排除分两级叠加: 内置默认清单兜住下载工具与操作系统的落盘垃圾, 每模型可再放一个 `.iCheck/exclude` 追加自定义模式; 内置清单共 7 项: `.msc`, `.mv`, `.DS_Store`, `Thumbs.db`, `.Spotlight-V100`, `desktop.ini`, `__MACOSX`

`.iCheck/exclude` 格式: 每行一个模式, `#` 开头是注释, 空行忽略, 行首行尾空白裁剪, 尾部 `/` 剥除 (所以 `logs` 与 `logs/` 等价)

匹配语义 (gitignore 的子集, 不支持 `**` 与取反):

- 模式不含 `/`: 匹配任意层级的单个路径组件, 命中目录组件即排除整棵子树 (`logs` 命中 `logs/x.txt`, 也命中 `a/logs/b.txt`)
- 模式含 `/`: 从模型根起逐组件对齐 (`sub/logs` 不命中 `a/sub/logs`)
- `*` 与 `?` 只在单个组件内匹配, 不跨 `/`

三条命令的作用点各不相同:

| 命令 | 作用 |
| ---- | ---- |
| `check` | 建基线前按 `.iCheck/exclude` 剔除上游清单命中的条目, 数量单独 WARN; 被剔除的条目不进基线, 也不计 `missing`; 所用清单原样写入记录的 `excludes` 字段 |
| `verify` | 每次现读 `.iCheck/exclude`, 与内置清单叠加过滤本地多出的文件, 命中的不报 `ADDED` |
| `generate` | 不读排除清单; 上游被剔除的条目本就不在基线, 若本地仍有该文件, 照常锚定, 计为无官方背书 |

内置清单只兜 `verify` 的 ADDED 过滤这一层: 上游清单本来就不含 `.msc`, `.mv` 这类下载工具落盘文件, 无需在 `check` 侧再滤一遍

注意区分两套"排除": `anchor_index.excluded` 是 `generate` 遍历本地目录时的跳过集 (`.iCheck`, `.git` 等, 建锚点时定死); `.iCheck/exclude` 是上面这套可随走随改的口径清单

清单变更守卫: `check` 重跑时, 当前 `.iCheck/exclude` 与记录里 `excludes` 不一致且未加 `-f` 会在 fetch 前直接拒绝 (不触网) — 基线口径变了, 旧判定续下去没有意义; 三条出路:

- 恢复 `.iCheck/exclude` 到建基线时的内容
- 加 `-f` / `--force` 用新清单从零重建基线 (新清单天然适用, 守卫不挡)
- 删除 `official_hash.json` 重新开始

```bash
./icheck check /data/models/deepseek-ai/DeepSeek-V4.1-Flash
ERROR: unexpected upstream response: the exclude list changed since /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/official/official_hash.json was built; restore .iCheck/exclude, re-run with -f/--force, or delete the record
```

命中排除时的 WARN 长这样 (模拟数据):

```bash
./icheck check -f /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Upstream manifest: 89 files
WARN: 2 files are excluded by the exclude list, they are not in the baseline
```

### 输出约定

**报告走 stdout, 日志走 stderr**

结果块与摘要是报告, `INFO` / `WARN` / `ERROR` / `DEBUG` 与进度行是日志

```bash
./icheck check <dir> --model <author>/<model> --source ms > report.txt 2> run.log
```

- `report.txt` 只有报告, 可以直接贴工单, 两次运行的输出也能直接 diff
- `run.log` 只有日志, 进度行在非终端下自动消失

**级别与时间戳**

| 级别    | 用途                          | 时间戳 |
| ------- | ----------------------------- | ------ |
| `DEBUG` | 排查用, 只在 `--debug` 时出现 | 有     |
| `INFO`  | 正常流程                      | 无     |
| `WARN`  | 需要你知道但没有挡住流程      | 无     |
| `ERROR` | 失败退出, 对应退出码 3        | 无     |

`ERROR` 只留给退出码 3 的故障, 校验不通过(退出码 1 与 2)是"活干完了", 不算工具出错

**批量与管道精简**

组合标志步数多于 1, 或模型目录多于 1 (子命令形态同样), 即进入批量输出; 单命令单模型完全不进批量, 输出逐字节稳定;完整格式约定见 [output](specs/output.md), 这里只给行为要点:

- stdout 省略 `[PASS]` 行, 每模型只留非 pass 行与摘要块; `FAIL` / `MISSING` / `ADDED` 等照常成行
- stderr 关掉普通 `INFO`, 只留 `WARN` / `ERROR` 与结构行; `--info` 恢复全量 `INFO`, `--debug` 隐含它 (恢复的只是 INFO 行, `[PASS]` 省略与完成行/总表不回退)
- 每模型跑完打一行完成行 `[ n] <path>  <status>`, 序号右对齐两位; 全部跑完打 `== Summary ==` 总表, 每模型一行, 同列再加 `, exit <code>`; 管道多步时 `<status>` 用竖线串联 (`generate PASS | verify PASS`); 结论按 verdict 显示, 只有缺失/多余时是 `verify WARNING`, 内容不符才是 `verify FAIL (exit 2)`
- 守卫拒绝与硬错误只保留 `ERROR` 行, 不打状态行; 批量下硬错误在总表记 `error` (子命令形态 `<步> error`); 所有输出只用 ASCII 字符

```bash
# 模拟数据: 两个正常模型, 一个缺文件 (WARNING), 一个没锚点 (硬错误)
./icheck -v /data/models/deepseek-ai/A /data/models/deepseek-ai/B /data/models/deepseek-ai/C /data/models/deepseek-ai/D
[ 1] /data/models/deepseek-ai/A  verify PASS
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2)
[ 3] /data/models/deepseek-ai/C  verify WARNING
ERROR: bad data: /data/models/deepseek-ai/D/.iCheck/anchor/anchor_index.json not found, run generate first
[ 4] /data/models/deepseek-ai/D  error

== Summary ==
[ 1] /data/models/deepseek-ai/A  verify PASS, exit 0
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2), exit 2
[ 3] /data/models/deepseek-ai/C  verify WARNING, exit 1
[ 4] /data/models/deepseek-ai/D  error, exit 3
```

整体退出码仍是各模型取最差; 报告与日志双流契约不变, 精简只是少打行, 贴工单时 stdout 依然自洽

**结果标签**

标签定宽 15 字符左对齐, 明细行缩进在其下

| 标签           | 含义                              |
| -------------- | --------------------------------- |
| `[PASS]`       | 内容与基准一致                    |
| `[FAIL]`       | 大小或内容与基准不符              |
| `[MISSING]`    | 基准里有, 磁盘上没有              |
| `[UNREADABLE]` | 存在但读不了(权限 / 不是普通文件) |
| `[ADDED]`      | 磁盘上有, 基准里没有              |

**退出码**

| 码  | 含义                                            |
| --- | ----------------------------------------------- |
| 0   | 全部通过                                        |
| 1   | 只有集合级差异(缺失 / 大小不符 / 多余 / 读不了) |
| 2   | 至少一处内容哈希不符                            |
| 3   | 工具 / 上游 / 数据 / 用法故障                   |

**摘要块 Result 判定**

| Result    | 条件                                                              |
| --------- | ----------------------------------------------------------------- |
| `PASS`    | 无失败, 无缺失, 无多余                                            |
| `WARNING` | 无失败但有缺失或多余: 集合不完整, 没有任何内容被证明损坏, 退出码仍为 1 |
| `FAIL`    | 至少一条失败(大小或内容不符, 或读不了)                           |

缺失单独计 `Missing`, 多余单独计 `Added`, 都不计入 `Failed`

**进度行**

只在 stderr 是终端时绘制, 用 `\r` 覆盖同一行, 不会写进重定向的文件; 批量/管道模式行首带模型上下文

```txt
running 12/90 files, 68.42/510.31 GB (13.4%)  3.53 GB/s  ETA 2m05s, 8 workers
```

速率是最近一个窗口的实测值, 判断瓶颈在存储还是 CPU 就看它; `ETA` 只在速率 > 0 时给出, `workers` 是当前实际在并发读取的线程数; 完整格式见 [output](specs/output.md)

### check

`check` 命令请求上游清单并在模型目录中生成官方 Hash, 然后逐个校验本地文件

```bash
./icheck check [<dir>...] [--model <author>/<model>] [--source <name>] [--revision <rev>] [-f | --force] [--upstream-only]
```

source

| 参数 | 来源        | 介绍                                             |
| ---- | ----------- | ------------------------------------------------ |
| `ms` | ModelScope  | [ModelScope 设计文档](providers/modelscope.md)   |
| `hf` | HuggingFace | [HuggingFace 设计文档](providers/huggingface.md) |

例如当前目录结构

```txt
deepseek-ai/
└── DeepSeek-V4.1-Flash/
    ├── model.safetensors.index.json
    ├── model-00001-of-00048.safetensors
    ├── model-00002-of-00048.safetensors
    └── ...
```

执行

```bash
# 检查模型的 ModelScope 官方 Hash
./icheck check /data/models/deepseek-ai/DeepSeek-V4.1-Flash deepseek-ai/DeepSeek-V4.1-Flash --source ms
INFO: Root: /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash
INFO: Fetching upstream manifest
INFO: Upstream manifest: 90 files

INFO: Checking model
INFO: Measured: sequential read 0.93 GB/s, SHA-256 0.58 GB/s per thread
INFO: Workers: start at 1 of 240 cores, raised while throughput improves

[PASS]          .gitattributes
[PASS]          LICENSE
[PASS]          README.md
[PASS]          config.json
...
[PASS]          model-00048-of-00048.safetensors
[PASS]          tokenizer.json

Files:  90
Passed: 90
Failed: 0
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/official/official_hash.json

Result: PASS
check PASS 90/90, 3m12s
```

会生成 official_hash.json

```txt
deepseek-ai/
└── DeepSeek-V4.1-Flash/
    ├── model.safetensors.index.json
    ├── model-00001-of-00048.safetensors
    ├── ...
    └── .iCheck
        └── official
            └── official_hash.json
```

设计细节见 [official_hash](specs/official_hash.md)

上游清单里包含 `.gitattributes` 这类点文件, 从别处拷贝模型时容易漏掉隐藏文件, 漏了会被报成 `[MISSING]`; 缺失单独计 `Missing`, 不计入 `Failed`, 只有缺失时 `Result: WARNING`, 退出码仍为 1

**两个来源的覆盖范围不一样**: ModelScope 对每个文件都给内容 SHA-256; HuggingFace 只给走 LFS 的文件(大权重)提供 `lfs.sha256`, 其余小文件只有 git blob SHA-1, 本工具只认内容 SHA-256, 所以这些文件不进基准, 也不会被校验

上游清单的总数两个平台一致; 差别在于 HuggingFace 只有 52 个带内容哈希, 其余文件在报告里以 `[UNCOVERED]` 逐行列出, 摘要单独计 `Uncovered`:

```bash
# ModelScope: 89 个文件全有哈希, 89 个都参与判定
INFO: Upstream manifest: 89 files

# HuggingFace: 同一个模型只有 52 个有哈希
INFO: Upstream manifest: 89 files
[UNCOVERED]     config.json
[UNCOVERED]     tokenizer.json
[UNCOVERED]     model.safetensors.index.json
...
[PASS]          model-00001-of-00048.safetensors
```

`[UNCOVERED]` 的文件不在判定之列: 它们**不计入** `Passed` / `Failed` / `Missing`, 不改变 `Result` 与退出码; 它表达的是"这次校验覆盖到哪", 防止只看 `Result: PASS` 就以为整个目录都过了; 批量模式下这些行与 `[PASS]` 行一起省略, 摘要里的 `Uncovered` 计数照常给出

#### 中断与续跑

- 每条判定结果确定后立即写回 `official_hash.json` 的 `files[].check` 并把整个文件原子重写刷盘, 中断后重跑会跳过已经通过的
- 续跑只发生在"上次没跑完"(存在 `pending` 条目)且未加 `-f` 时; 上次已跑完则先提示退出, 加 `-f` / `--force` 才全量重验
- 续跑判定只看被跟踪文件的 sha256: 全部一致就允许续跑 (commit 移动本身不算差异, 见下); 有条目不同则拒绝, 提示用 `--revision` 钉住旧版本, 或删除 `official_hash.json` 重新开始; 错误里带 commit 范围 `(commit <old8> -> <new8>)` 便于定位上游版本
- `.iCheck/exclude` 与建基线时记下的 `excludes` 不一致同样拒绝, 且发生在 fetch 之前不触网; 出路见 [排除清单](#排除清单)

```bash
INFO: Checking model
INFO: Resume: 86 already passed, 3 to verify
```

上次已跑完时直接提示退出, 不联网也不重算:

```bash
./icheck check /data/models/deepseek-ai/DeepSeek-V4.1-Flash
ERROR: the previous check completed; re-running would re-hash every file, pass -f/--force to force it (with --revision to pin an older snapshot), or delete official_hash.json and start over
```

`check` 的计算量集中在 SHA-256 上, 大型模型通常是最慢的一步; 它跑完之后 `verify` 只需要重算 BLAKE3

#### 上游变更检测

抓取清单后拿记录里的 `source.commit` 与上游 HEAD 比对, 回答"上游有没有动过", 包括逐文件比对看不见的无哈希文件 (HF 的 `README.md`, `chat_template.jinja` 等):

- 未传 `--revision` 且 commit 变了: 先打一行摘要 WARN (model id, `old8 -> new8`, tracked 的 changed, added, removed 计数, uncovered changed 计数), 再按 changed -> added -> removed, tracked 先于 uncovered 的顺序最多列 10 个名字行, 最后一行溢出指针指向 `--upstream-only`
- 传了 `--revision`: 不打警告 (钉住是有意的), commit 照常记录
- 只是提示: 不影响 `Result` 与退出码, 也不强制 `-f`, 被跟踪文件的哈希没变就没有重算的理由
- tracked 指 `files[]` 里的文件, uncovered 指 `uncovered[]` 里的文件; 后者永不参与判定 (字段语义见 [official_hash](specs/official_hash.md))

警告行示意 (字段按设计稿, 具体文案以合并后的实现为准):

```bash
WARN: upstream moved: deepseek-ai/DeepSeek-V4.1-Flash: commit 1589ebaa -> 3e2f1b00, tracked 2 changed, 1 added, 0 removed, uncovered 1 changed
WARN:   changed model.safetensors.index.json
WARN:   changed chat_template.jinja
WARN:   added   config.json
WARN:   changed README.md
WARN:   ... and 6 more (run --upstream-only for the full list)
```

#### --upstream-only

`check` 与含 check 的组合形态 (`-c` / `--check`) 接受, 只抓上游清单比对, 不读本地文件也不做哈希; `-g` / `-v` 拒绝:

```bash
./icheck check <dir> --model <author>/<model> --upstream-only
```

- stdout 打报告: commit 范围, tracked 与 uncovered 的完整 changed / added / removed 列表, 末尾 `Status`; 版式与 `Status` 取值见 [output](specs/output.md)
- 旧记录没有 uncovered 指纹时, 报告的 `Uncovered` 段打 `not recorded` (不写 0); BASELINE 的 `Tracked` / `Uncovered` 行给清单量 (`N files`), 不是变更计数; 旧记录没有旧 commit 时 `Commit` 行带 `(record has no commit)` 注记
- 退出码: `UNCHANGED` 与 `BASELINE` 为 0, `CHANGED` 为 1, `ERROR` 为 3; 批量取最差
- 没有旧记录时打印基线 (Commit 行只有新 commit), `Status: BASELINE`, 退出码 0, 此时用当前 `.iCheck/exclude` 过滤
- 守卫: "已完成"与 exclude 变更两道守卫都不生效; 有旧记录时用记录里的 `excludes` 过滤当前清单 (本地改配置不会冒充上游移动), 当前清单与记录不同时打一行提示
- 批量: 每个模型块前打 `Model: <path>`, 顺序即参数顺序, 整体退出码取最差
- 适合调度巡检, 只看上游动没动, 不触碰大文件

### generate

假设当前目录结构

```txt
deepseek-ai/
└── DeepSeek-V4.1-Flash/
    ├── model.safetensors.index.json
    ├── model-00001-of-00048.safetensors
    └── ...
```

执行 `generate` 命令会在模型目录中生成 [锚点索引](specs/anchor_index.md) 和 [锚点哈希](specs/anchor_hash.md)

```bash
./icheck generate /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash

INFO: Local files: 90
INFO: Computing BLAKE3: 90 files, 510.31 GB
INFO: Measured: sequential read 0.95 GB/s, BLAKE3 1.95 GB/s per thread
INFO: Workers: start at 1 of 240 cores, raised while throughput improves

Files:  90
Passed: 90
Failed: 0
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/anchor/anchor_index.json

Result: PASS
```

生成

```txt
deepseek-ai/
└── DeepSeek-V4.1-Flash/
    ├── model.safetensors.index.json
    ├── model-00001-of-00048.safetensors
    ├── ...
    └── .iCheck
        └── anchor
            ├── anchor_index.json
            └── anchor_hash.json
```

[锚点索引](specs/anchor_index.md) 设计细节
[锚点哈希](specs/anchor_hash.md) 设计细节

锚点已存在时直接提示退出, 不重算:

```bash
./icheck generate /data/models/deepseek-ai/DeepSeek-V4.1-Flash
ERROR: an anchor already exists for this model; re-generating re-hashes every file, pass -f/--force to force it (or delete the anchor files first)
```

前置: `official_hash.json` 里所有条目都必须是 `pass`, 否则拒绝建立锚点

```bash
./icheck generate /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash

INFO: Checking model

[FAIL]          README.md

Files:  90
Passed: 89
Failed: 1

Result: FAIL

WARN: Refusing to anchor: the official check has not fully passed
WARN: Re-run with -f to anchor anyway
```

`-f` / `--force` 放开这道前置, 用于"确实有无关紧要的文件(如 README)缺失或被改过, 但模型本体没问题"的场景

```bash
./icheck generate /data/models/deepseek-ai/DeepSeek-V4.1-Flash -f
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash

WARN: -f, skipping the official check (1 of 90 files not passed)

[FAIL]          README.md

WARN: fail/unreadable files are anchored as-is, without official backing
WARN: missing files are not anchored; verify will not expect them anymore

INFO: Local files: 90
INFO: Computing BLAKE3: 90 files, 510.31 GB
...
Files:  90
Passed: 90
Failed: 0
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/anchor/anchor_index.json

Result: PASS
```

`-f` 只放开前置检查, **不改写 `official_hash.json` 里的状态**, 两条后果要清楚

- `fail` / `unreadable` 的文件仍在本地, 会按当前字节照常锚定, 只是没有官方背书
- `missing` 的文件不在本地, 因此不进 `anchor_hash`, `verify` 的期望集合里也就没有它们, 此后巡检不会报它们缺失

本地比官方清单多出来的文件也会被锚定, 但 `generate` 目前不会把它们单独列出来

### verify

使用已经生成的 [锚点索引](specs/anchor_index.md) 校验模型

分两步: 先只做集合级比对(只 stat 不读字节), 再对大小一致的文件计算 BLAKE3

```bash
./icheck verify /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash
INFO: Anchor: 90 files

INFO: Quick check passed, starting verification

INFO: Measured: sequential read 1.52 GB/s, BLAKE3 5.19 GB/s per thread
INFO: Workers: start at 1 of 240 cores, raised while throughput improves
[PASS]          .gitattributes
[PASS]          config.json
[PASS]          model-00001-of-00048.safetensors
...
[PASS]          tokenizer.json

Files:  90
Passed: 90
Failed: 0
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/anchor/anchor_index.json

Result: PASS
```

同一个模型在刚跑完 `check` 或 `generate` 之后立刻 `verify`, 数据还在页缓存里, 速率会显著高于第一次

多出来的文件报 `[ADDED]`, 与缺失同级: 单独计 `Added: N`, 计入 `Result` 判定与退出码 (只有多余文件时 `Result: WARNING`, 退出码 1), 但不计入 `Failed` — 内容或大小不符的 `FAIL` 优先级不变

## 失败样例

```bash
./icheck verify /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash
INFO: Anchor: 90 files

[MISSING]       model-00042-of-00048.safetensors
[FAIL]          model-00013-of-00048.safetensors
                  Expected: 7389761368
                  Actual:   4194304000
[ADDED]         notes.md
                  Size: 120

INFO: Quick check: 1 missing, 1 failed, 1 added, starting verification

[PASS]          config.json
[PASS]          model-00001-of-00048.safetensors
...
[FAIL]          model-00007-of-00048.safetensors
                  Expected: f03ee0b7a016781235e0c135f16710f54d2492d3f2a1ea0a6f7bad857fc41c4f
                  Actual:   6b1d9e4a72c0f38b5e8d1a4f7c2b9e6d3a8f5c1e4b7d0a3f6c9e2b5d8a1f4c7e

Files:  90
Passed: 87
Missing: 1
Failed: 2
Added:  1
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/anchor/anchor_index.json

Result: FAIL
```

`Passed` / `Missing` / `Failed` 只统计锚点里的文件, 多余的文件单独计 `Added`

## 选项

| 选项               | 适用       | 说明                                                          |
| ------------------ | ---------- | ------------------------------------------------------------- |
| `-h` / `--help`    | 全部       | 帮助, 写在命令后面也生效                                      |
| `-V` / `--version` | 全部       | 版本 (原 `-v` 短标志已让给 verify 步, 见组合标志与多模型)     |
| `-c` / `-g` / `-v` | 组合形态   | 选择步骤: check / generate / verify, 可簇写 (`-cgv`) 也可长写法, 见组合标志与多模型 |
| `--debug`          | 全部       | 诊断信息: 请求耗时, 响应解析, 探测数字, 并发窗口决策, 逐文件判定; 隐含 `--info` |
| `--info`           | 全部       | 批量/管道精简模式下恢复全量 `INFO` 行 (单命令本就全量, 无效果) |
| `--source <name>`  | `check`    | 上游平台: `ms` / `modelscope`, `hf` / `huggingface`, 默认读记录, 首次默认 `ms` |
| `--revision <rev>` | `check`    | 钉住上游 revision, 默认平台默认分支; 钉住时不打上游移动警告   |
| `--upstream-only`  | `check`    | 只抓清单比对 commit 与文件指纹, 不做本地哈希; 退出码 0 无移动 / 1 有移动 / 3 错误, 报告见 [output](specs/output.md) |
| `-f` / `--force`   | `check` / `generate` | check: 无视旧状态强制全量重验, 已跑完时越过提示退出, 中断时也不续跑; generate: 放开"官方校验必须全通过"与"锚点已存在"这两道前置 |

环境变量

| 变量             | 说明                                             |
| ---------------- | ------------------------------------------------ |
| `ICHECK_WORKERS` | 硬指定并发线程上限, 默认按实测吞吐在运行中自适应 |

**代理**

`check` 取上游清单时的 HTTP 请求走 ureq 的 proxy-from-env, 读这几个环境变量 (顺序即优先级, 取第一个能解析的):

```txt
ALL_PROXY > all_proxy > HTTPS_PROXY > https_proxy > HTTP_PROXY > http_proxy
```

- 地址 scheme 支持 `http://`, `socks5://` / `socks://`, `socks4://`, `socks4a://`; **不支持 `https://`** 代理 (ureq 2.12.1 不识别, 该变量被静默跳过, 请求走直连)
- 用户名密码可内嵌: `http://user:pass@host:port`
- `NO_PROXY` / `no_proxy` **不受支持**: ureq 的 proxy-from-env 不读它们, 内网直连主机也会被代理, 有需要就只在内网环境不设代理变量

**端点覆盖**

`check` 的两个上游 API 基地址可被覆盖, 用于镜像站或网关:

| 变量                  | 平台        | 默认值                        |
| --------------------- | ----------- | ----------------------------- |
| `MODELSCOPE_ENDPOINT` | ModelScope  | `https://www.modelscope.cn`   |
| `HF_ENDPOINT`         | HuggingFace | `https://huggingface.co`      |

- 只收 `http://` / `https://` 开头的完整地址, 非法的报 Usage 并带变量名与取值
- 尾部 `/` 剥除 (`https://hf-mirror.com/` 与 `...com` 等价); 空值与纯空白当作未设置
- 覆盖了非默认端点时, fetch 打一行 `INFO: Endpoint: <base>` 让镜像可见; 代理不在这里打日志, 由 ureq 静默生效

`--debug` 的每一行都带毫秒时间戳, 排查并发问题时能按时间把窗口决策与逐文件判定排起来

命令或选项打错时会提示最接近的那个, 属于别的命令的选项会直接说明归属

```bash
./icheck veraty /data/models
ERROR: unknown command: veraty, did you mean `verify`?

./icheck verify /data/models -f
ERROR: verify: unknown option -f, it only applies to check and generate

./icheck check /data/models a/b --revesion master
ERROR: check: unknown option --revesion, did you mean `--revision`?
```

---
created: 2026-12-09T18:40:00+08:00
updated: 2026-12-18T16:52:58+08:00
---

# NOTES

会话中确认过的坑与结论的落盘处, 新条目附证据出处, 过时的条目改写而不是删除历史结论时另起新条目说明取代关系

## check 只遍历上游清单

`check` 的循环域是上游清单, 不遍历本地目录, 因此没有排除规则; 本地多出来的文件与它无关, `ADDED` 是 `verify` 的职责

坑: 期望 `check` 报告本地多余文件会落空, 它连这些文件的存在都不感知

## generate `-f` 的 missing 不锚定

`-f` / `--force` 放开 "官方校验必须全通过" 与 "锚点已存在" 两道前置, 但**绝不改写 `official_hash.json` 的状态**

- `missing` 的文件不在本地, 不进 `anchor_hash`, `verify` 的期望集合里也就没有它们, 此后巡检不再报它们缺失
- `fail` / `unreadable` 的文件仍在本地, 按当前字节照常锚定, 只是没有官方背书
- "哪些文件没有官方背书" 始终可查: `anchor_index.summary.official_files` 与 `total_files` 的差

坑: 以为 `-f` 之后 verify 还会盯着当初缺失的文件, 实际期望集合已经缩小

## ADDED 的口径变迁

- 最初文档把 ADDED 计入退出码 1 的 "集合级差异", 但当时的行为从来不是这样: `non_pass = broken + hash_failed`, added 只上报告 → 5b0afa7 对齐文档, 0eafa0c 钉住 added-only = PASS 退出码 0, 488b369 修帮助文本
- **2026-12-09 用户拍板反转** (cc790ab 落地): ADDED 与 MISSING 同级, `non_pass` 计入 added, added-only → `Result: WARNING` 退出码 1; `Failed` 计数与 FAIL 优先级不变 (内容不符仍 2); 文档三处 (cli.md 退出码表 / verify 节, DESIGN.md verify 节) 已同步
- 坑: 两次改动方向相反, 判断某次构建的口径以代码为准 (`result_of(failed, missing, added)` 三参即新口径), 不要凭记忆

## `.msc` / `.mv` 是下载工具的本地元数据

实测 (2026-12-09): 模型目录里出现的 `.msc` 与 `.mv` 两个文件

- ModelScope 上游清单 167 个条目中无此二文件 (0 命中), 现行官方 SDK 源码也搜不到这两个名字
- `.mv` 是纯文本, 形如 `Revision:master,CreatedAt:1770121019`, 记录下载分支与时间; `.msc` 是二进制 pickle, 含 `Path → 文件名` 结构的下载清单
- 推断: 老版本 modelscope SDK 或某个基于它的下载器写的, 名字无官方定义
- 模型推理不读这两个文件; 34ecfe6 起二者已在内置排除清单里, `verify` 不再把它们报成 `ADDED`, 无需删除

坑: 把它们当成模型本体文件写进基准, 换一台机器就没有这两个文件, verify 会报 `MISSING`

## 版本号节奏

- `Cargo.toml` 的 `version` 是静态字段, 功能提交从不自动改它; bump 是发布动作, 未 tag 未 push 前同一开发版本号可持续累积
- tag 规范 (全局 AGENTS.md): 正式版 `vMAJOR.MINOR.PATCH`, 开发阶段 `v0.x.x`, 预发布加后缀 (如 `v0.1.0-rc.1`)
- **预发布阶段规则**: 未到生产发布前, 版本必须带后缀 (`-alpha.N` / `-beta.N` / `-rc.N`), 不允许裸版本号; 生产发布才去掉后缀
- `.github/workflows/release.yml` 的 verify job 校验 tag 版本 == `Cargo.toml` 版本, 不一致直接失败; 触发模式 `v*`, 带 `-` 的 tag 自动标记为 GitHub prerelease (不占 latest)
- 例: `-cgv` 组合标志 (acb6856) 落在 0.2.0 bump (3f75dde) 之前, 所以 0.2.0 已包含它, bump 之后没有新代码提交就不再动版本号
- **发布节奏 (issue #27)**: prerelease 后缀是给外部测试者的发布通道, 不是构建号; 日常批次只 bump 版本 + 跑 CI, 不发 GitHub Release; 预发布只在里程碑手动 `workflow_dispatch` 发布; autotag 只处理无后缀的正式版本
- 反例: 6 天内连发 4 个 prerelease (alpha.2/3/4 与 0.7.0-alpha.1), 没有外部消费者, Releases 页被内部构建淹没

坑: "改了功能为什么二进制还叫旧版本" — 因为没发版, 功能提交与版本 bump 解耦

## chrono 迁移到 time (issue #12)

- chrono 被 RustSec 标记 unmaintained (RUSTSEC-2026-0543, 无修复版本), 2026-12-11 迁移到 `time` 0.3
- 记录里的时间戳统一为 UTC 秒精度 (`2026-12-11T06:21:01Z`), 不再带本地时区偏移; `--debug` 日志时间戳同样为 UTC
- 旧记录里的 `+08:00` 形式照常读取 (字段是字符串, 不做解析), 无需迁移
- 坑: `time` 的 RFC3339 well-known 格式默认带纳秒, 记录用自定义格式保持秒精度

## 快照续跑的拒绝条件

续跑前 `verify_same_snapshot` 按哈希清单比对, 不依赖平台的 revision 语义, 命中任一条即 `ERROR` 退出码 3:

- 条目数不同
- 上游新增了记录里没有的文件 (`upstream added {}`)
- 某文件的 `sha256` 与记录不同 (`upstream changed: sha256 of {} differs`)

处理路径二选一: `--revision` 钉住旧快照, 或删除 `official_hash.json` 从头开始

坑: 上游只改了 README 这类小文件也会导致续跑被拒 (它的 sha256 变了), 这不是工具故障, 是快照身份机制按设计工作; 别去改代码绕过它, 用上面两条路径

## 排除功能 (34ecfe6)

两级清单叠加, 作用点各不相同:

- 内置清单 (7 项): `.msc`, `.mv`, `.DS_Store`, `Thumbs.db`, `.Spotlight-V100`, `desktop.ini`, `__MACOSX` — 只兜 `verify` 的 ADDED 过滤, 上游清单本来就不含这些下载工具落盘文件, `check` 侧无需再滤
- 自定义清单 `<模型根>/.iCheck/exclude`: 每行一个模式, `#` 注释, 空行与首尾空白忽略, 尾 `/` 剥除; 不含 `/` 的模式命中任意层级单组件 (目录命中即整棵子树), 含 `/` 从根起逐组件对齐, `*` `?` 不跨 `/`, 不支持 `**` 与取反
- `check`: 建基线前按自定义清单剔除上游条目 (WARN 数量, 不计 missing), 清单原样记入 `official_hash.json` 的 `excludes`
- `verify`: 每次现读 `.iCheck/exclude` + 内置清单过滤本地多余文件, 命中的不报 `ADDED`
- `generate`: 不读排除清单 — 上游被剔除的条目本就不在基线, 本地若还有该文件照常锚定, 计无官方背书

坑与语义:

- 清单变更守卫: `check` 重跑时当前文件与记录 `excludes` 不符且无 `-f` → fetch 前拒绝 (不触网); 出路是恢复清单 / `-f` 用新清单重建 / 删记录; `.msc/.mv` 条目的处理方式从 "删掉或加排除" 变成 "写进 `.iCheck/exclude` 即可", verify 不再拖 WARNING
- 别把 `.iCheck/exclude` 与 `anchor_index.excluded` 混为一谈: 后者是 generate 建锚时的本地遍历跳过集 (`.iCheck`, `.git` 等, 定死在锚点里), 前者是可随走随改的口径清单
- `verify` 现读而 `check` 记快照: 改 `.iCheck/exclude` 后 `verify` 立即生效, `check` 必须先过守卫

## 代理与端点覆盖 (73ed5a5)

- `check` 的上游 HTTP 走 ureq proxy-from-env, 读取顺序 `ALL_PROXY > all_proxy > HTTPS_PROXY > https_proxy > HTTP_PROXY > http_proxy`, 取第一个能解析的
- 代理 scheme 实测: `http://`, `socks5://` / `socks://`, `socks4://`, `socks4a://` 可用; **`https://` 不可用** — ureq 2.12.1 的 `Proxy::new` 不识别该 scheme, 变量被静默跳过, 请求走直连 (任务书里写的 http/https/socks5 与实测不符, 以代码为准)
- `NO_PROXY` / `no_proxy` 不被 ureq proxy-from-env 读取, 想豁免内网主机只能靠不设代理变量
- 端点覆盖 `HF_ENDPOINT` / `MODELSCOPE_ENDPOINT`: 只收 http(s) 完整地址, 尾 `/` 剥除, 空值/空白当未设置, 非法值报 Usage 带变量名与取值; 非默认端点 fetch 时打 `INFO: Endpoint: <base>`
- 覆盖也写进 `official_hash.json` 的 `source.url` (溯源可见镜像地址)

## 输出分级与批量精简 (8ce4174, 状态行由 a1080d6 统一)

- 双流契约未动: 报告仍走 stdout, 日志仍走 stderr; 精简只发生在批量/管道 (步数 >1 或目录数 >1), 单命令单模型逐字节不变
- 精简内容: stdout 省 `[PASS]` 行; stderr 关普通 INFO, 保留 WARN/ERROR; a1080d6 起取消 `==== Root ====` 分隔线, 改每模型完成行 `[ n] <path>  <status>`, 总表 `== Summary ==` 每模型一行
- `--info` / `--debug` 显式优先于精简: 恢复的是 INFO 行, **不恢复 `[PASS]` 行也不去掉总表** — 想要逐字节旧输出就老老实实单命令单模型跑
- a1080d6 统一状态语言, issue #30 起只用 ASCII: `PASS` / `WARNING` / `FAIL (exit n)` / `error`, 结论按 verdict 判, 不看退出码, 完成行与总表行同列; 管道多步竖线串联 `generate PASS | verify PASS`
- 硬错误总表形态: 管道 (labels 空) 记 `error`, 子命令记 `<步> error`, 原因在 ERROR 行; 守卫拒绝不打状态行
- 进度行是终端专属的结构输出, 不过 INFO 过滤, 批量下照常绘制, 行首带 `<path> [<step>]` 上下文, 内容以 `running` 开头

坑: 脚本里若靠 `[PASS]` 行统计通过文件数, 批量模式会数到 0 — 用摘要块的 `Passed:` 行代替

## 已完成校验的重跑守卫

上次已跑完 (无 `pending` 条目) 时直接提示退出, 不联网也不重算; `-f` / `--force` 才全量重验, 且 `-f` 无视旧状态, 连中断续跑也跳过

坑: 脚本里无脑循环 `icheck check` 会拿到退出码 3 而不是静默跳过, 需要显式带 `-f`

## 上游未覆盖的文件必须逐行可见

上游没给内容 SHA-256 的文件 (HF 上接近一半) 不能只报个数量: 报告逐行给出 `[UNCOVERED]`, 摘要单独计 `Uncovered`, 它们不参与判定也不改退出码

坑: 早期版本只在 WARN 里报"37 files ... not covered", 用户无法知道是哪些文件, `Result: PASS` 会被误读成整个目录都过了

## WARNING 不等于 FAIL

只有缺失/多余时退出码是 1, 与内容不符的 FAIL 共用 1, 但结论不同: 状态行与批量完成行必须按 verdict 渲染 (`WARNING` vs `FAIL (exit 2)`)

坑: 早期实现从退出码反推状态, 报告写着 `Result: WARNING` 而状态行是 `FAIL exit 1`

## 模型 ID 的入口只有 --model

位置参数第二个以前兼作显式模型 ID, 但它与"第二个模型目录"无法区分: ID 恰好是本地存在的路径时会被当成多模型, 同一个模型跑两遍并撞已完成守卫; 现在显式 ID 走 `--model`, 老写法保留一个版本并打弃用警告, 位置参数里的重复目录按规范路径去重

坑: 文档曾示范 `icheck c deepseek-ai/X deepseek-ai/X` (路径 + 同名 ID), 这个写法正是歧义的触发点

## 上游 commit 写进记录 (issue #32)

- `official_hash.json` 的 `source.commit` 记抓取时上游仓库 HEAD 的 commit: HuggingFace 用 `sha`; ModelScope 不暴露仓库级 commit, 字段缺省 (逐文件 `files[].revision` 已带 commit)
- 上游移动时 check 打 `WARN: upstream moved: commit <old8> -> <new8>`; 只给可见性, 不改续跑判定 (判定看逐文件哈希)
- 续跑被拒时错误里附 `(commit <old8> -> <new8>)`, 用户能直接定位上游哪一版到哪一版
- 这补上了 HF 的盲区: README/jinja 等没有内容哈希的条目不进清单, 逐文件比对看不见它们的更新, 只有仓库 commit 能暴露
- 旧记录没有该字段时反序列化为 None, 兼容; 缺省时不落盘 null (记录约定不允许 null 字段)

## 上游变更检测 (issue #36, 设计已定稿, 待合并核对实现)

- 记录层扩展: `source.commit` (所请求 revision 的 HEAD, 显示前 8 位), `source.revision` (仅 `--revision` 时写), `uncovered[]` (`{ path, size, blob? }`; blob 是平台 git blob SHA-1, 只做变更指纹, 永不参与完整性/Result)
- 警告: commit 变化且未传 `--revision` 时一行 WARN (model id, old8 -> new8, tracked changed / added / removed, uncovered changed), 随后最多 10 个文件名, 超出指向 `--upstream-only`; 不影响 `Result` 与退出码, 不强制 `-f`
- 续跑: tracked sha256 全一致即可续跑, commit 移动本身不算差异; 拒绝时错误带 commit 范围
- `--upstream-only` (check, 含 `-c` / `--check`): 只抓清单 diff, 不读本地文件; 退出码 0 无移动 / 1 有移动 / 3 错误, 批量取最差; 无旧记录打印基线退出 0; `-g` / `-v` 拒绝
- 已定稿 (设计): 警告 = 摘要行 + 最多 10 个名字行 (changed -> added -> removed, tracked 先于 uncovered) + 溢出指针; `-c` / `--check` 接受 `--upstream-only`; "已完成"与 exclude 变更守卫不生效, 有记录时用记录 `excludes` 过滤当前清单 (与当前不同打一行提示), BASELINE 用当前清单; 批量每模型一块, 块前打 `Model: <path>`, 退出码取最差; `ERROR` 报告只打 `Upstream` 与 `Status: ERROR`; `source.revision` 仅 `--revision` 时原样写入, 默认分支不写; 新记录 `uncovered` 恒存在 (可为空数组)
- 已核对实现 (3d5390f): `warn_lines` / `render_report` 与本文档逐字符一致 (含 `WARN:` 前缀与对齐空格); 补充记录未在初稿覆盖的形态: 旧记录 `Uncovered: not recorded`, BASELINE 的 `Tracked: N files` / `Uncovered: N files`, 旧记录 commit 行的 `(record has no commit)` 注记, ERROR 的 `Upstream` 是模型 ID 或路径

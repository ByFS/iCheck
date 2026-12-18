---
created: 2026-09-24T10:54:00+08:00
updated: 2026-12-18T16:18:23+08:00
---

## 术语

| 术语     | 设计文档                                 | 含义                           |
| -------- | ---------------------------------------- | ------------------------------ |
| 官方哈希 | [official\_hash](specs/official_hash.md) | 来自下载平台的一些元数据和哈希 |
| 锚点索引 | [anchor\_index](specs/anchor_index.md)   | 包含锚点配置信息的元数据       |
| 锚点哈希 | [anchor\_hash](specs/anchor_hash.md)     | 用于本程序校验的主哈希         |

## 原理

iCheck 的信任基础是一条锚点链

1. 首次校验以平台提供的哈希为基准
2. 首次校验通过后对文件内容计算 BLAKE3 写入本地锚点索引
3. 后续分发检查时重新计算 BLAKE3 并与锚点比对
4. 若锚点不一致则进一步排查文件是否分发过程出现损坏

> [!IMPORTANT]
> 信任边界: 锚点仅用于证明 "文件与首次记录一致", 不能替代官方校验

## 性能

典型 NVMe SSD 和多线程 CPU 的环境中, 锚点校验相比每次重新计算 SHA-256 最高可提升约 30 倍

在 HDD 与 SATA SSD 上读带宽先成为瓶颈, BLAKE3 相对 SHA-256 的优势有限, 只有在高性能场景下, 多线程 BLAKE3 才能兑现全部收益

## 流程

```txt
                 Internet
                    │
                    ▼
               用户下载模型
          User downloads the models
                    │
                    ▼
         ┌──────────────────────┐
         │     iCheck check     │
         │                      │
         │   获取官方校验信息   │
         │   Obtain official    │
         │  verification data   │
         └──────────┬───────────┘
                    │
                 验证通过
                    │
                    ▼
         ┌──────────────────────┐
         │   iCheck generate    │
         │                      │
         │    生成可信锚点      │
         │ Trusted Anchor Points│
         └──────────┬───────────┘
                    │
                    ▼
      ╔═══════════════════════════╗
      ║        内网模型分发       ║
      ║   Internal Distribution   ║
      ╚═════════════╤═════════════╝
                    │
         ┌──────────┴──────────┐
         │                     │
         ▼                     ▼
     内网机器 A              内网机器 B
Internal Machine A      Internal Machine B
         │                     │
         ▼                     ▼
   iCheck verify          iCheck verify

   检查可信锚点           检查可信锚点
Verify Anchor Points   Verify Anchor Points
         │                     │
         └──────────┬──────────┘
                    ▼
                   比较
                 Compare
                    │
             ┌──────┴──────┐
             │             │
             ▼             ▼
           通过           失败
           PASS           FAIL
```

### check

`check` 需要联网: 通过官方渠道获取上游清单, 与本地文件比对建立基准

它只遍历上游清单, 不遍历本地目录; 建基线前按 `.iCheck/exclude` 过滤清单条目, 本地多出来的文件
不属于它的职责(`verify` 才会报 `ADDED`, 且 ADDED 同样先过排除清单)

产出 `.iCheck/official/official_hash.json`

1. 请求上游文件清单, 按 `.iCheck/exclude` 剔除命中条目 (数量单独 WARN, 被剔除者不进基线也不计
   `missing`), 清洗后写入 `official_hash.json`, 每个条目的 `files[].check` 初始为 `pending`,
   所用清单记入记录的 `excludes` 字段
2. 逐文件判定: 文件缺失记 `missing`; 读不了或不是普通文件记 `unreadable`; 大小不符记 `fail`,
   不再算哈希; 大小一致才计算本地 SHA-256, 与上游一致记 `pass`, 不符记 `fail`(内容哈希不符)
3. 每条判定结果确定后立即把整个 `official_hash.json` 原子重写, 中断后最多重算在途的文件
4. 重跑时: 存在 `pending` 条目按快照续跑; 已跑完(无 `pending`)先提示退出, 加 `-f` / `--force` 才全量重验
   `-f` 一律无视旧状态: 即使上次是中断的也不续跑, 从头重算
5. 抓取后比对 `source.commit`: 移动且未传 `--revision` 时打一行 WARN (tracked 的 changed / added / removed
   与 uncovered changed 计数, 最多 10 个文件名); 不影响 `Result` 与退出码, 也不清空续跑资格

全流程:

```txt
                     check 开始
                        │
                        ▼
               读旧 official_hash.json
                        │
                        ▼
              fetch 前守卫 (两条, 任一命中
              ERROR 退出 3, 不触网):
              1. excludes 与当前 .iCheck/exclude
                 不符且无 -f → 恢复清单, -f 重建,
                 或删除记录
              2. 已跑完且无 -f → 提示 -f 强制重验
                 或删除记录
                        │
                        ▼
               抓取上游文件清单 (联网)
                        │
            ┌───────────┴───────────┐
            ▼                       ▼
         抓取失败                  抓取成功
       ERROR 退出 3     ┌───────────────────┐
                        │ 没给哈希的文件: 报告里 │
                        │ 逐行 [UNCOVERED],     │
                        │ 不进基准, 不计判定    │
                        ├───────────────────┤
                        │ 命中 exclude 清单:  │
                        │ WARN 剔除, 不进基线, │
                        │ 不计 missing        │
                        ├───────────────────┤
                        │ commit 移动: WARN 一 │
                        │ 行计数, 不影响判定   │
                        └───────────────────┘
                                               │
                                               ▼
                            ┌──────────────────┴─────────┐
                            ▼                            ▼
                       有 pending 条目                无 pending 条目
                            │                      (首次, 或已加 -f)
                            ▼                            │
                        比对快照是否一致                    │
                    ┌───────┴────────┐                   │
                    ▼                ▼                   │
                 快照一致            快照不一致              │
              续跑: 保留已判状态,   ERROR 退出 3: 提示     │
              跳过已 pass 且大小   --revision, 或删除      │
              未变的文件           official_hash.json    │
                    │                                     ▼
                    │                          → 全量重验 (不比快照)
                    │                                     │
                    └───────────────────┬─────────────────┘
                                               ▼
                                        建任务清单: 遍历过滤后的清单
                                               │
                                               ▼
                                   并发执行单文件判定 (见下), 窗口限流
                                               │
                                               ▼
                                 每条判定结果确定后立即原子刷盘,
                                 中断最多重算在途的文件, 盘上的
                                 pass 续跑时跳过
                                               │
                                               ▼
                                   failed > 0 → Result: FAIL
                                   仅 missing > 0 → Result: WARNING
                                   否则 → Result: PASS
                                               │
                                               ▼
                                     退出码: PASS→0, 内容哈希不符→2,
                                     其余集合级差异→1
```

单文件判定分支:

```txt
                清单里的一个文件条目
                        │
           续跑时已 pass 且本地大小没变?
           ┌────────────┴────────────┐
           ▼                         ▼
        是, 跳过                   需要判定
       保持 pass                     │
                          ┌──────────┼──────────┐
                          ▼          ▼          ▼
                      文件不存在  读不了,     文件在
                          │       或不是       │
                          ▼       普通文件      │
                       → missing    ▼          │
                                → unreadable   │
                                 (记 Failed)   │
                                               ▼
                                        大小与上游一致?
                                     ┌───────┴───────┐
                                     ▼               ▼
                                   不一致             一致
                            → fail (记 Failed,     计算 SHA-256
                             不再算哈希)           (中途读错 → unreadable)
                                      │                │
                                      │       ┌────────┴────────┐
                                      │       ▼                 ▼
                                      │     哈希一致          哈希不符
                                      │     → pass      → fail (记 Failed,
                                      │                    内容哈希不符)
```

条目状态与"完成"的定义见 [official_hash](specs/official_hash.md)

#### 上游变更检测

- 记录层: `source.commit` 记所请求 revision 的 HEAD commit; `uncovered[]` 记上游未给内容哈希的文件 (`{ path, size, blob? }`), `blob` 是 git blob SHA-1, 只做变更指纹
- 抓取后: commit 与记录不同 → 未传 `--revision` 时打 WARN; 续跑只按 tracked sha256 判定, commit 移动本身不阻止续跑
- 无哈希文件的更新只有 commit 比对看得见 (HF 的 `README.md`, `chat_template.jinja` 等); 它们永不进入 verify, 锚点与 Result
- `--upstream-only` (check, 含 `-c` / `--check`): 跳过本地哈希与判定, 只做上游 diff; "已完成"与 exclude 变更守卫都不生效; 有记录时用记录里的 `excludes` 过滤当前清单 (当前清单不同打一行提示), BASELINE 用当前清单; 批量每模型一块, 块前打 `Model: <path>`
- 退出码: 0 无移动 / BASELINE, 1 有移动, 3 错误; 批量取最差; 没有旧记录时打印基线并退出 0

```txt
                check --upstream-only
                        │
                        ▼
              读旧 official_hash.json
        ┌───────────────┴───────────────┐
        ▼ 无                            ▼ 有
  抓清单, 打印基线               抓清单 (--revision 或默认分支)
  Status: BASELINE, exit 0              │
                                        ▼
                         commit + tracked sha256 + uncovered blob 比对
                                        │
                    ┌───────────────────┴───────────────────┐
                    ▼                                       ▼
              无差异                                    有差异
         Status: UNCHANGED, exit 0            完整列表, Status: CHANGED, exit 1
```

### generate

建立本地锚点(离线)

产出 `.iCheck/anchor/anchor_hash.json` 和 `.iCheck/anchor/anchor_index.json`

前提: `official_hash.json` 里所有条目都是 `pass`; 锚点已存在时先提示退出, 加 `-f` / `--force` 才重生成

1. 读 `official_hash.json` 取模型身份信息, 并检查上面的前提
   - 存在非 `pass` 条目时拒绝建立锚点, 列出未通过项
     - `-f` / `--force` 放开这道前置, 但**绝不改写 `official_hash.json` 的状态**
   - `-f` 时仍列出无官方背书的文件, 并提示后果
2. 遍历本地模型目录(按内置排除规则, 写进 `anchor_index.excluded`), 逐文件计算 BLAKE3
3. 写 `anchor_hash.json`
4. 汇总覆盖情况与逐文件大小, 最后写 `anchor_index.json`

`-f` 的后果要清楚: `missing` 的文件不在本地, 因此不进 `anchor_hash`, `verify` 的期望集合里
也就没有它们, 此后巡检不会报它们缺失; `fail` / `unreadable` 的文件仍在本地, 会按当前字节
照常锚定, 只是没有官方背书

因为 `official_hash.json` 的状态不被改写, "哪些文件没有官方背书"始终可查:
`anchor_index.summary.official_files` 与 `total_files` 的差

### verify

校验本地模型(离线)

前提 `anchor_index.json` 与 `anchor_hash.json` 已存在

1. 读 `anchor_index.json` 取排除规则与两份数据文件位置
2. 从 `anchor_hash.json` 取逐文件清单与大小做集合级比对
3. 集合级比对
   - `MISSING` 索引有记录但磁盘无文件
   - `FAIL` 大小不匹配
   - `UNREADABLE` 存在但读不了(权限 / 不是普通文件)
   - `ADDED` 磁盘有文件但索引无记录: 判定前先过两层排除 (内置清单 + 每次现读的
     `.iCheck/exclude`), 命中的不算多余; 剩余与 `MISSING` 同级, 摘要单计 `Added: N`,
     计入 `Result` 判定与退出码 (多余即 `WARNING` + 1), 不进 `Failed`
4. 只对集合级对比通过的文件计算 BLAKE3
5. 与 `anchor_hash.json` 的基准值比对
6. 分开输出 "集合级差异" 和 "内容不符" 的结果与汇总

### 并发约定

- **输出与并发无关**: `files[]` 与结果块都按 `name` 的字节序排序, 两次运行的输出逐字节一致
- 并发只用在"逐文件算哈希"这一段, 目录遍历, 写盘, HTTP 都是串行
- 线程数一次起满(上限为可用核数), 真正同时在读的线程数由闸门控制, 运行中只改这个数, 没有线程创建销毁开销
- 默认从 1 开始按实测吞吐爬山: 先测一窗作为基准, 之后翻倍试, 吞吐改善就继续翻倍,
持平或变差就退回上一档并停手, 窗口至少 1 秒且至少读到 64 MiB, 最多 3 秒
- 开工前会读一个真实文件的前 32 MiB, 量出单线程顺序读带宽与单线程哈希率, 但**只用于报告**,
不用它决定并发数: 它量的是单流顺序读, 而并发读会把访问模式打成随机
- `ICHECK_WORKERS` 可硬指定线程上限, 自动控制在混合存储与特殊挂载上会猜错, 需要这个逃生口
- 两个并行轴(跨文件, 文件内)不能同时开, 文件内并发只对 BLAKE3 有意义, SHA-256 结构上不可并行
- **介质会在运行中改变**: 刚被上一轮读过的数据还在页缓存里, 速率可以是磁盘的数倍, 缓存耗尽后掉回磁盘速率,
而控制器只在停手之前调整, 所以它可能拿着缓存期的最优值跑完磁盘期, 这是已知的取舍

## 功能

参见 [cli](cli.md)

## 上游

[modelscope 设计文档](providers/modelscope.md)

[huggingface 设计文档](providers/huggingface.md)

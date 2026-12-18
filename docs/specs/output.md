---
created: 2026-12-11T10:30:00+08:00
updated: 2026-12-18T16:52:58+08:00
---

# output

iCheck 输出格式的统一约定, 以 `a1080d6` 之后的行为为准;机器可读的是退出码, 人读的是下面的双流

## 双流契约

| 流 | 内容 |
| --- | --- |
| stdout | 报告: 结果行与摘要块 |
| stderr | 日志 (`INFO` / `WARN` / `ERROR` / `DEBUG`), 状态行, 批量完成行, 总表, 进度行 |

- stdout 只含报告, 单命令单模型时结果行全量 (含 `[PASS]`), 批量模式只留非 pass 行与每模型摘要块
- stderr 含一切人读输出与日志, 重定向后进度行消失 (非 TTY 不绘制), 其余照常落进日志文件
- 报告与日志不混流: `> report.txt 2> run.log` 得到可贴工单的报告与可审计的日志

## 日志级别

| 级别 | 默认 | `--info` | `--debug` | 时间戳 |
| --- | --- | --- | --- | --- |
| `INFO` | 单命令可见, 批量默认关 | 全量恢复 | 全量 (隐含 `--info`) | 无 |
| `WARN` | 始终可见 | 同左 | 同左 | 无 |
| `ERROR` | 始终可见, 对应退出码 3 | 同左 | 同左 | 无 |
| `DEBUG` | 不可见 | 不可见 | 可见 | 有 |

- 批量/管道触发条件: 组合标志步数 > 1, 或模型目录数 > 1, 二者其一即进入精简输出; 子命令形态同样判定
- 精简内容: stdout 省略 `[PASS]` 行, stderr 关普通 `INFO`, 只留 `WARN` / `ERROR` 与结构行 (完成行, 总表)
- `--info` 只恢复 `INFO` 行, 不回退 `[PASS]` 省略, 也不去掉完成行与总表; `--debug` 在 `--info` 基础上追加带毫秒时间戳的诊断行
- 单命令单模型不触发精简, 输出与 `--info` 无关, 逐字节稳定

## 状态语言

统一状态词, 全部为 ASCII 字符 (老旧终端与串口控制台可显示, 不依赖 Unicode 字体):

| 状态词 | 含义 |
| --- | --- |
| `PASS` | 通过 |
| `WARNING` | 警告 (集合不完整) |
| `FAIL` | 失败或错误 (内容不符 / 硬错误) |
| `error` | 硬错误 (步骤未完成, 原因见 `ERROR` 行) |

### 单命令收尾状态行

每步跑完打一行, 结构 `命令 结果 数字, 耗时`, 落在 stderr:

```txt
check    PASS 90/90, 3m12s
check    PASS 52/52, 37 uncovered, 3m12s
generate PASS 90 files, 3m12s
verify   PASS 88/90, 12.4s
check    WARNING missing 1, 1m02s
verify   WARNING missing 1, added 1, 0.0s
verify   FAIL exit 2, 3m12s
generate FAIL exit 1, 0.0s
```

- `check` / `verify` 的数字是 `pass/total`; `generate` 是 `N files`; check 有未覆盖条目时追加 `, N uncovered`
- 结论来自 verdict 而不是退出码: 只有 missing / added 时退出码同为 1, 但状态行是 `WARNING`, 不是 `FAIL`
- WARNING 只列缺失与多余 (check 另列 uncovered) 的具体数, 数字位不再重复 pass/total
- FAIL 列退出码; 守卫拒绝与硬错误走 `ERROR` 行, **不打状态行**

### 批量完成行与总表

批量模式每个模型跑完打一行完成行, 序号右对齐两位, 形态 `[ n] <path>  <status>`:

```txt
[ 1] /data/models/deepseek-ai/A  verify PASS
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2)
[ 3] /data/models/deepseek-ai/C  verify WARNING
[ 4] /data/models/deepseek-ai/D  error
```

全部跑完打总表, 表头 `== Summary ==`, 每模型一行, 与完成行同列再加 `, exit <code>`:

```txt
== Summary ==
[ 1] /data/models/deepseek-ai/A  verify PASS, exit 0
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2), exit 2
[ 3] /data/models/deepseek-ai/C  verify WARNING, exit 1
[ 4] /data/models/deepseek-ai/D  error, exit 3
```

- 每步的结论同样按 verdict, 不是按退出码: `verify WARNING` 与 `verify FAIL (exit 2)` 区分开
- 管道跑多步时, `<status>` 用竖线串联各步结果: `generate PASS | verify PASS`
- 硬错误在总表里的形态: 子命令批量记 `<步> error`, 管道形态 (labels 为空) 记 `error`, 原因在 `ERROR` 行
- 退出码是各模型取最差 (0 < 1 < 2 < 3), 命令级错误 (解析/用法) 在循环前中止, 不产完成行与总表

## --upstream-only 报告

`--upstream-only` 只抓清单做上游 diff, 不读本地文件; 报告走 stdout, 全 ASCII, 与统一输出语言一致:

```txt
Upstream: deepseek-ai/DeepSeek-V4.1-Flash-1214
Commit:   1589ebaa -> 3e2f1b00
Tracked:  2 changed, 1 added, 0 removed
  changed model.safetensors.index.json
  changed chat_template.jinja
  added   config.json
Uncovered: 1 changed, 0 added, 0 removed
  changed README.md
Status:   CHANGED
```

- `Upstream`: model id; `ERROR` 时打模型 ID 或路径
- `Commit`: `old8 -> new8`, 只显示前 8 位; 旧记录没有旧 commit 时给 `<new8> (record has no commit)`; 没有旧记录时只有新 commit
- `Tracked` / `Uncovered`: 有记录时给计数行 (`N changed, N added, N removed`), 随后列完整文件名, 不截断; tracked 指 `files[]`, uncovered 指 `uncovered[]`
- 旧记录没有 uncovered 指纹时, `Uncovered` 段打 `not recorded`, 不写 0, 也不列名字
- BASELINE 时 `Tracked` / `Uncovered` 两行是清单量 (`N file` / `N files`), 不是 changed / added / removed 计数:

```txt
Upstream: deepseek-ai/DeepSeek-V4.1-Flash
Commit:   3e2f1b00
Tracked:  90 files
Uncovered: 37 files
Status:   BASELINE
```

- `Status`: `UNCHANGED` / `CHANGED` / `BASELINE` / `ERROR`
- 退出码: `UNCHANGED` 与 `BASELINE` 为 0, `CHANGED` 为 1, `ERROR` 为 3
- 批量: 每个模型一块, 块前打一行 `Model: <path>`, 顺序即参数顺序, 整体退出码取最差
- `ERROR` 时报告只打 `Upstream` 与 `Status: ERROR`, 明细仍在 stderr, 退出码 3:

```txt
Upstream: deepseek-ai/DeepSeek-V4.1-Flash
Status:   ERROR
```

## 进度行

只在 stderr 是终端时绘制, 用 `\r` 原地覆盖, 重定向后完全消失; 格式:

```txt
running 12/90 files, 68.42/510.31 GB (13.4%)  3.53 GB/s  ETA 2m05s, 8 workers
```

- `<done>/<total> files` 已判文件数; `<a>/<b> GB (<pct>)` 已读字节与百分比
- `R.RR GB/s` 与 `ETA <t>` 只在速率 > 0 时给出 (起步窗口速率不稳, 不算 ETA)
- 末尾 `<n> workers` 是当前实际在并发读取的线程数
- 批量/管道模式行首带模型上下文 `<path> [<step>] `, 一眼看出在哪个模型哪一步

## 耗时格式

| 区间 | 格式 | 例 |
| --- | --- | --- |
| < 60s | 一位小数秒 | `4.5s`, `0.0s` |
| < 1h | 分 + 两位秒 | `3m12s` |
| ≥ 1h | 时 + 两位分 | `1h02m` |

## 对齐与序号

- 序号统一右对齐两位: `[ 1]` 到 `[ 9]`, 之后 `[10]`, `[11]`
- 完成行与总表行同列: `[ n] <path>  <status>`, 总表行尾追加 ` · exit <code>`
- stdout 结果标签定宽 15 字符左对齐, 明细行缩进在标签列之下
- 标签词表: `[PASS]` `[FAIL]` `[MISSING]` `[UNREADABLE]` `[ADDED]` `[UNCOVERED]`; 其中 `[UNCOVERED]` 只出现在 check 报告里, 表示上游未给内容哈希, 不参与判定的文件, 精简模式下与 `[PASS]` 行一样省略

## 完整样例

以下为模拟数据

单命令 (stdout 与 stderr 混排示意):

```txt
$ icheck verify /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Root: /data/models/deepseek-ai/DeepSeek-V4.1-Flash
INFO: Source: ModelScope
INFO: Model ID: deepseek-ai/DeepSeek-V4.1-Flash
INFO: Anchor: 90 files

[PASS]          config.json
[PASS]          model-00001-of-00048.safetensors
...
[PASS]          tokenizer.json

Files:  90
Passed: 90
Failed: 0
State:  /data/models/deepseek-ai/DeepSeek-V4.1-Flash/.iCheck/anchor/anchor_index.json

Result: PASS
verify PASS 90/90, 3m12s
```

批量 (stdout 非 pass 行 + 各模型摘要块, stderr 完成行与总表):

```txt
$ icheck -v /data/models/deepseek-ai/A /data/models/deepseek-ai/B /data/models/deepseek-ai/C
[FAIL]          model-00013-of-00048.safetensors        # 只 B 有
                  Expected: 7389761368
                  Actual:   4194304000

Files:  90                                            # A 的摘要块
Passed: 90
Failed: 0
Result: PASS

Files:  90                                            # B 的摘要块
Passed: 89
Failed: 1
Result: FAIL

[ 1] /data/models/deepseek-ai/A  verify PASS
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2)
ERROR: bad data: /data/models/deepseek-ai/C/.iCheck/anchor/anchor_index.json not found, run generate first
[ 3] /data/models/deepseek-ai/C  error

== Summary ==
[ 1] /data/models/deepseek-ai/A  verify PASS, exit 0
[ 2] /data/models/deepseek-ai/B  verify FAIL (exit 2), exit 2
[ 3] /data/models/deepseek-ai/C  error, exit 3
```

管道 (单模型三步, 步级竖线串联):

```txt
$ icheck -cgv /data/models/deepseek-ai/DeepSeek-V4.1-Flash --source ms
[ 1] /data/models/deepseek-ai/DeepSeek-V4.1-Flash  check PASS | generate PASS | verify PASS

== Summary ==
[ 1] /data/models/deepseek-ai/DeepSeek-V4.1-Flash  check PASS | generate PASS | verify PASS, exit 0
```

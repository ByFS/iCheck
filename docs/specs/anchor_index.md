---
created: 2026-09-26T15:55:00+08:00
updated: 2026-10-08T12:33:14+08:00
---

## anchor_index

- 记录索引信息

```json
{
    "tool": "icheck 0.1.0",
    "created_at": "2026-09-25T01:20:00+08:00",
    "updated_at": "2026-09-25T13:40:00+08:00",
    "official_hash": ".iCheck/official/official_hash.json",
    "anchor_hash": ".iCheck/anchor/anchor_hash.json",
    "excluded": [
        ".iCheck",
        ".git",
        ".cache",
        "__pycache__",
        "*.lock"
    ],
    "source": {
        "platform": "modelscope",
        "model_id": "deepseek-ai/DeepSeek-V4.1-Flash",
        "url": "https://modelscope.cn/models/deepseek-ai/DeepSeek-V4.1-Flash"
    },
    "summary": {
        "total_files": 89,
        "official_files": 89,
        "blake3_files": 89
    }
}
```

## 字段

- `official_hash` / `anchor_hash` 两份数据文件相对模型根目录的路径, `verify` 靠它定位
- `excluded` 建立锚点时用的排除规则, `verify` 遍历本地目录时读它
- `created_at` 首次建立的时间, 之后重建保持不变; `updated_at` 每次重建都会更新
- `source` 抄自 `official_hash.json`, 让锚点脱离上游记录也能说明来源

## summary

- `total_files` 锚点覆盖的文件数
- `official_files` 其中有官方背书的数量, **只统计 `official_hash` 里 `check` 为 `pass` 的条目**
- `blake3_files` 有 BLAKE3 的数量

`-f` 强行建立锚点时后两个数会分开, `total_files` 与 `official_files` 的差就是没有官方背书的文件数

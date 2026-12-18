---
created: 2026-12-18T18:00:00+08:00
updated: 2026-12-18T18:00:00+08:00
---

# Changelog

版本号遵循 vMAJOR.MINOR.PATCH; 开发阶段使用 v0.x 与预发布后缀, 正式版本从 1.0.0 开始

## 1.0.0 (待发布)

首个正式版本, 汇总 v0.1.0 之后的全部能力

### 新增

- `check` / `generate` / `verify` 三个子命令, 以及 `-c` / `-g` / `-v` 组合标志 (固定按 check → generate → verify 顺序, 失败短路)
- 多模型校验: 每个位置参数是一个模型目录, 模型 ID 取路径最后两级; 批量退出码取最差
- `--model` 显式指定模型 ID, 旧的第二位置参数保留并打弃用警告
- 两级排除清单: 内置忽略 (`.msc` `.mv` `.DS_Store` 等) 与 `.iCheck/exclude` 自定义 glob
- 上游移动检测: 记录上游 commit, 移动时警告并列出变化; `--upstream-only` 只比对上游清单
- 未覆盖文件: `[UNCOVERED]` 逐行列出, 不参与判定
- 逐条原子落盘: 每条判定确定后立即写盘, 中断只重算在途文件
- 批量输出精简: 每模型一行完成行再加总表; `--info` 恢复完整日志, `--debug` 输出内部决策
- 代理与端点覆盖: `HTTPS_PROXY` / `ALL_PROXY` / `http_proxy` 等环境变量, `HF_ENDPOINT` / `MODELSCOPE_ENDPOINT`
- 输出格式规范 (docs/specs/output.md) 与纯 ASCII 输出

### 破坏性变更

- 平台参数从位置参数改为 `--source` 选项, 默认 ModelScope
- `-v` 表示 verify, 版本改用 `-V`
- 已完成的 check 拒绝重跑, 需 `-f`; generate 在存在未通过文件时拒绝, 需 `-f`
- 多余文件计入集合级差异: 只有 `[ADDED]` 时为 `Result: WARNING` 且退出码 1
- 输出改为纯 ASCII, 不再依赖终端字体

### 修复

- 续跑快照比对改用排除过滤后的清单, 排除项不再误拒续跑
- 符号链接的 `.iCheck` 状态目录一律拒绝, 防止状态写到模型目录之外

### 安全

- `cargo audit` 纳入 CI 与每日定时扫描, 依赖零告警
- 记录写入采用临时文件 + fsync + 原子改名

### 环境

- 最低 Rust 1.88, edition 2024
- 平台: Linux x86_64, Linux ARM64, Windows x86_64; macOS 在 1.0 范围之外

---
created: 2026-09-25T00:43:00+08:00
updated: 2026-12-11T12:30:00+08:00
---

# iCheck

[![CI](https://github.com/ByFS/iCheck/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/ByFS/iCheck/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/ByFS/iCheck?include_prereleases&label=release)](https://github.com/ByFS/iCheck/releases)

iCheck 是一个 AI 模型完整性校验工具, 利用官方哈希建立可信基准并通过可信锚点实现快速验证

## 背景

从 Hugging Face, ModelScope 等平台下载 AI 模型体积巨大, 在做完整性校验时常见以下痛点

- **模型文件体积巨大**: 大型 AI 模型通常包含数百 GB 甚至 TB 级文件, 完整计算 SHA-256 需要较长时间
- **重复校验成本高**: 模型在服务器之间分发时, 每次重新计算完整 SHA-256 都会产生大量 I/O 和计算开销
- **官方校验信息分散**: Hugging Face, ModelScope 等平台提供的模型校验信息格式不同, 需要手动整理和比对
- **内网分发缺少高效的校验方式**: 内网环境中, 模型已经经过官方哈希验证后, 没有必要每次都重新执行完整 SHA-256

本项目解决的问题:

- **建立可信基准**: 首次使用官方 SHA-256 验证模型, 验证通过后建立可信基准
- **可信锚点实现快速校验**: 基于可信模型生成 `anchor_index` 和 `anchor_hash`, 后续通过可信锚点快速验证模型完整性

## 安装

从 [Releases](https://github.com/ByFS/iCheck/releases) 下载对应平台的二进制:

- `icheck-linux-x86_64` (Linux x86_64)
- `icheck-linux-arm64` (Linux ARM64)
- `icheck-windows-x86_64.exe` (Windows x86_64)

每个文件附带同名 `.sha256` 校验和, 下载后用 `sha256sum -c` 核对

## 快速开始

首次校验一个模型 (以 ModelScope 为例):

```bash
icheck check /path/to/model --source modelscope <author>/<model>
icheck generate /path/to/model
icheck verify /path/to/model
```

一条命令跑完三步 (check, generate, verify):

```bash
icheck -cgv /path/to/model
```

批量校验一层目录, 模型 ID 取路径最后两级:

```bash
icheck -c models/<author>/*
```

只看上游是否变化, 不读本地文件:

```bash
icheck check /path/to/model --upstream-only
```

退出码: 0 全部通过, 1 集合级差异 (含 WARNING), 2 内容哈希不符, 3 出错

## 文档

[设计总纲](docs/DESIGN.md)
[命令行](docs/cli.md)
[输出格式](docs/specs/output.md)
[官方哈希格式](docs/specs/official_hash.md)
[锚点索引格式](docs/specs/anchor_index.md)
[锚点哈希格式](docs/specs/anchor_hash.md)

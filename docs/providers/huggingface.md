---
created: 2026-09-25T00:40:00+08:00
updated: 2026-12-18T16:18:23+08:00
---

## 接口请求

### 接口一

`check` 只用这个接口取文件清单

GET `https://huggingface.co/api/models/{author}/{model_name}?blobs=true`

E.g. <https://huggingface.co/api/models/deepseek-ai/DeepSeek-V4.1-Flash?blobs=true>

带 `&revision={分支或完整 commit}` 可钉住某个版本, 不带就用默认分支

这个接口返回的 `siblings` 就是文件清单, 不含目录; 对照 `/tree/{revision}?recursive=true`, 同一个仓库后者给 96 条, 其中 7 条是目录, 所以用 `siblings` 更省事

| 字段                  | 演示值                           | 对应 official_hash | 说明                                     |
| --------------------- | -------------------------------- | ------------------ | ---------------------------------------- |
| `siblings[].rfilename` | `model-00001-of-00048.safetensors` | `files[].name`     | 仓库相对路径, 含子目录                   |
| `siblings[].size`     | `970533624`                      | `files[].size`     | 内容字节数, 与 `lfs.size` 一致           |
| `siblings[].lfs.sha256` | `886aebda...e4ff89`            | `files[].sha256`   | 内容 SHA-256, **只有走 LFS 的文件才有**  |
| `siblings[].blobId`   | `9b59a7525c7b7870bd2cbdc41a4e91fd63fcb6cb` | `uncovered[].blob` | git blob SHA-1, 只做变更指纹, 不参与完整性 |
| `sha`                 | `1589ebaa...728522`              | `source.commit`    | 所请求 revision 的 HEAD commit, 记录基于哪一版 |

`id` 字段是仓库名, 与命令行给的 `model_id` 相同, 不落盘也不参与校验

`sha` 是所请求 revision 的 HEAD commit (不带 `--revision` 时即默认分支的最新 commit; 钉住某个 commit 时就是该 commit), 抓取时写进 `source.commit` (小写化); 它让 check 能报告上游移动, 包括 README/jinja 这类没有内容哈希, 逐文件比对看不见的更新; 上游没给 `sha` 时字段缺省, 不写 null

### 只认内容 SHA-256

同一份内容, HF 的 `lfs.sha256` 与 ModelScope 的 `Sha256` 逐条一致(实测 52 个文件 0 处不符), 所以两个平台可以共用同一套结构

但 HF 只给走 LFS 的文件提供内容 SHA-256, 其余文件只有 `blobId`, 那是 git blob 的 SHA-1(`sha1("blob <len>\0" + content)`), 不是内容哈希; 本工具只把它记入 `uncovered[].blob` 作为变更指纹 (判断上游改没改过), 不参与完整性校验与 Result

实测 `deepseek-ai/DeepSeek-V4.1-Flash`: 89 个文件里 52 个有 `lfs.sha256`, 剩下 37 个(`config.json`, `tokenizer.json`, `model.safetensors.index.json`, `inference/*.py` 等)只有 `blobId`, 它们不进 `files[]`, 只以 `uncovered[]` 做变更指纹, `check` 会以 WARN 报出未覆盖的数量

### revision

`siblings[]` 里没有"该文件最后一次修改的 commit", 所以落盘的 `files[].revision` 一律为空串

### 接口二

按文件取内容, 可用于手工核对

- `https://huggingface.co/{author}/{model_name}/resolve/main/{file_name}` 给**文件内容**
- `https://huggingface.co/{author}/{model_name}/raw/main/{file_name}` 对走 LFS 的文件给的是 **LFS 指针**(约 130 字节的文本, 里面写着 oid 与 size), 不是内容

示例

<https://huggingface.co/deepseek-ai/DeepSeek-V4.1-Flash/resolve/main/DeepSeek_V41_Tech_Report.pdf>

### 错误形态

仓库不存在时 HF 回的是 **401**, 正文为 `{"error":"Invalid username or password."}`, 不是 404, 直接抛出去会把模型名打错的人带偏, 所以本工具把它改写成 "the repository was not found or it needs a token"

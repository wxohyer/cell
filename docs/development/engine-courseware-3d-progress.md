# 内燃机课件 3D 实施与验收记录

依据[八步实施计划](engine-courseware-3d-plan.md)。2026-09-10 用户批准全部实施，最后统一验收。
验证范围为 macOS + Metal。源码起点 `23cbed76693c2cf8eafae244925c10d8f2adaaa6`。

| 阶段 | 实现 | 自动化 | 原生运行/画面 |
| --- | --- | --- | --- |
| S1 导入与测试底座 | 已接入 | 四个受影响包 550 通过、0 失败、4 个显式性能/GPU用例忽略；另有聚焦回归 | 工程已生成、原生进程已启动；Mac 锁屏，交互与画面待补 |
| S2 灯光与显示基础 | 未开始 | 待验 | 待验 |
| S3 PBR 与环境照明 | 未开始 | 待验 | 待验 |
| S4 MatCap | 未开始 | 待验 | 待验 |
| S5 节点动画 | 未开始 | 待验 | 待验 |
| S6 骨骼动画 | 未开始 | 待验 | 待验 |
| S7 机械预演 | 未开始 | 待验 | 待验 |
| S8 综合交付 | 未开始 | 待验 | 待验 |

## S1 当前变更

- `import_gltf_source` 复用已有 prepared graph 一次发布；保留严格自包含 GLB 入口。
  root 64 MiB、外部来源累计 128 MiB，转换保留原有 decoded/working/output 独立限额。
- Mac Host 保留已打开的包目录；逐级 `openat` + `O_NOFOLLOW`/`O_DIRECTORY` 防止路径和链接逃逸，
  `O_NONBLOCK` + 文件类型校验拒绝 FIFO 等特殊文件。包被改名后仍绑定原目录身份。
- 正式 Editor 的“导入模型”支持 glTF/GLB；“取消导入”请求取消而不丢弃运行中的项目任务。
- 项目创建走共享生命周期命令，Host 绑定权限；已发布但未打开的工程带明确回执，未知结果不盲目重试。
- `three-d-acceptance` feature 下新增 `cell_3d_acceptance` 工具。通过正式生命周期、导入与编辑 Command
  创建两个包装等价的命名装配体，并验证几何/像素一致、失败不改项目、保存关闭重开；不覆盖已有项目。

## 可复现入口与生成物

```bash
python3 scripts/three_d_acceptance_assets.py
python3 scripts/three_d_acceptance_assets.py --verify-only
cargo run --locked -p cell_editor --features three-d-acceptance --bin cell_3d_acceptance -- s1 exports/engine-courseware-acceptance
```

最后一条仅用于不存在的项目目标；已有工程保留，可换新的输出根目录重新生成。
产物位于 Git 忽略的 `exports/engine-courseware-acceptance/`：

- `projects/01-gltf-import.cell/`：选择目录打开，再打开 `Main.scene`。
- `sources/` 与 `asset-manifest.json`：六个官方 GLB、1K HDR、README/许可、固定版本和摘要。
- `sources/CellImportFixture/`：自建 glTF/GLB、外部 BIN 与 PNG；无第三方模型版权内容。
- `evidence/s1/`：项目检查、包级测试日志与后续原生运行证据。

Khronos 来源固定 `90d7ede14c7e280af263824604b427a1ca02cb66`，下载脚本锁定每个文件 SHA256/字节数。
来源准备通过有界下载、缓存复用、离线校验与异常保留回归；这些检查不等于 Khronos Validator 或 Cell 渲染验收。

## S1 环境限制

原生 `cell_editor_desktop` 已用验收工程启动。CUA 返回 `The Mac is locked and automatic unlock could not unlock it`，
因此未声称原生窗口操作或目视通过。已通知用户解锁，期间继续后续实现；解锁后补齐该层证据。
文档检查改为检查 Git 管理和未忽略的新 Markdown，避免将下载资源的上游 README 相对链接当成本仓库文档错误。

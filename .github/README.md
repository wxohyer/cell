# 仓库自动化

当前跨平台构建和验证入口是 [Rust workflow](workflows/rust.yml)：使用仓库锁定的工具链，
覆盖结构检查、格式、Clippy、工作区及文档测试、内存作者模式、Windows DB/项目恢复和浏览器存储/会话回归。
完整口径见[验证入口](../docs/development/build-and-test.md#验证矩阵)。

macOS 验证完 LFS 后，会保留同一提交的原始 UI 字体构建输入 7 天，用于复现构建失败。
下载到本地后仍按仓库 LFS 指针核对原始大小和 SHA-256，不用替代字体改变测试输入。

## 已退役的性能生成器

2026-09 的 transaction-profile、transaction-controller-profile、three-editor-audit
生成器及其历史分支 workflow 已退出当前 main。它们依赖旧包名、旧迁移 API 和已经移除的
注入目标，不能继续向现行源码插入计时器。

历史源码保留在
[审查基线](https://github.com/wxohyer/cell/tree/dac1293870b70aa9d08b320993061f22322f9d3d/.github)。
需要复核旧测量时，使用与记录一致的历史提交和生成清单；当前
[three_editor_audit.py](../scripts/three_editor_audit.py) 仅保留 `summarize` 及已生成历史
二进制的 `run` 校验，不再提供会改写源码的 `prepare`。

持续性能测量应放入现行 crate 的 bench/example，通过真实 API 编译并记录进程结果。
历史日志和日期化验收记录保持原样，不把旧测量声明为当前 main 的性能结果。

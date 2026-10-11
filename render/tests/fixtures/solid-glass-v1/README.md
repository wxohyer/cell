# 固定实体玻璃数学参考

`matrix.json` / `input.u32le` 固定 629 个输入，`reference.json` 由独立 f64
Fresnel、GGX、折射方向与实际方向 PDF 计算；`gates.json` 是预先固定的数值门。
GPU producer 位于 [pathtrace_solid_shader.rs](../../pathtrace_solid_shader.rs)，
分别使用两种生产 shader 来源路径。helper 证据不替代完整 Job、介质栈、材料 ABI
或实际窗口；完整边界见[实体玻璃](../../../docs/solid-glass.md)。

在仓库根运行，输出目录必须是新的 `/Volumes/App/codex` 子目录：

```sh
python3 render/tests/fixtures/solid-glass-v1/make_matrix.py --out /Volumes/App/codex/solid-glass-matrix-verify
python3 render/tests/fixtures/solid-glass-v1/selfcheck_checker.py --out /Volumes/App/codex/solid-glass-checker-verify
python3 render/tests/fixtures/solid-glass-v1/check_capture.py --raw /Volumes/App/codex/solid-glass-gpu/raw.u32le --output /Volumes/App/codex/solid-glass-gpu/check.json
```

生成与 checker 自检不改仓库固定参考。自检用合成输出验证 checker，并注入四种命名
错误验证拒绝；合成输出不是 GPU 证据。真实输出使用每行 20 个 u32、可选 16 字节
版本头；保留原输入位值与实际离散分支计数，不能用重新归一化方向或生产函数重算期望。

固定相对门为 `1/2048`，方向绝对门为 `2^-15`，Fresnel selector 与独立 f64 参考至多
2 个 UInt24 bins。实际输出方向的 f/PDF/weight 仍单独验证。修改采样算法必须解释
参考模型变化，不按观察到的失败输出重新设门。

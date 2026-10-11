# 布料 Cycles 受控输入

[render-cycles.py](render-cycles.py)与 `render/tests/pathtrace_sheen_jobs.rs` 定义相同的六个
平面／正交相机／白色环境场景：前三个隔离微纤维闭包，后三个覆盖白基底与有色纤维。
平面视角分别为 `N·V = 1 / 0.5 / 0.2`，纤维粗糙度为 `0.25 / 0.5 / 1`；
参数在脚本和 Rust 输入中显式声明，不导入 glTF，因此不混入来源转换差异。

Cell 使用每像素 64 样本，Cycles 使用 512 样本；均关闭去噪、两次 bounce、无透明膜，
线性原始图保存 `.rgba32f`，Cycles 同时保存 32 位 EXR。PNG 只用于浏览，不用于数值门。

Cell Job 的固定均值门为 `abs(Cell - 独立方向反照率) < 0.0005 + 0.008 * reference`，
每一个 RGB 通道分别比较，不按标准误或本次结果扩大容差。系数、PDF 和采样的更严格
门由 `cloth_sheen.rs` 的独立 f64 GPU probe 承担，不能用白环境均值替代角分布验证。

脚本要求 `/Volumes/App/codex` 下全新目录，实际执行需要主任务分配渲染时段。
输入文件存在不表示已运行 Cycles 或完成图像比较；每次执行记录二进制版本、哈希、
样本数、输出哈希与实际均值。不同 Cycles 版本的 Principled 基底变化要单独解释，
不得通过改参考图或放宽门槛消除差异。

2026-10-11 已实际运行：Apple M4 / Metal 的 Cell 两 ABI 六场景全部通过原有方向反照率门；
Blender 5.2.0 LTS Cycles CPU 两线程六场景正常结束。Cell 两 ABI 原始像素完全一致；
Cell/Cycles RGB 均值的最大绝对差为 `0.000256684`。该白环境平面配方只验证受控方向反照率，
复杂照明、角分布与完整 Principled 基底仍需独立对照。执行生成物保留输入、源码与二进制
哈希、线性图和实际均值，未修改系数或扩大生产数值门。

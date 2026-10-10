# 光追输入布局与可取消复制

`pathtrace::input_layout` 提供纯 CPU 的已冻结 `TraceScene` 布局计算和深复制。
正式 Host 与实验 Host 共用同一实现；本模块不读取项目、目录、来源文件或 GPU，
也不授权来源、分配持久身份或把候选变成作者状态。

## 准入与计数

`estimate_scene_copy` 根据实际长度计算复制所需的管理布局；`retained_scene_bytes`
根据实际容量计算现有输入的布局。两者包含场景值、字符串、外层表、属性数组、嵌套
UV 表、纹理 mip 表和像素，使用检查过的加乘法。共享输入、外层 Arc 控制块、
分配器页粒度、递归栈、准备输出、GPU 与旧新结果重叠由调用方另行计数。

`AdditionalCapacity` 为后续舞台组合预留网格、对应实例、材质、灯光和诊断槽，
其 `bytes` 必须加到复制预算中；预留槽不是已完成的场景内容。
Host 应在开始复制前准入估算，不把复制函数调用本身当作整体内存预算。
`reserve` 使用 fallible 精确预留，并拒绝实际容量与请求不同的情况。
`tree_node_bytes`／`tree_layout_bytes`共用锁定Rust B=6的保守容器布局，计inline字段和对齐，
不计嵌套字符串／值的独立堆或分配器隐藏开销；实验Host的旧树预算函数委托此实现。

## 复制与生命周期

`copy_scene`、`copy_scene_with_capacity` 和 `copy_geometry` 在表元素及每 4096 个
属性值之间检查取消。失败或取消只丢弃未完成复制，不修改来源。
完整材质因子、IOR/specular、六个采样角色及贴图转换随输入保留，不重新解析作者 JSON。
`copy_mip`与`copy_string`公开同一 fallible 复制实现，完整Scene复制和正式来源桥共用。
mip复制保留RGBA8／RGBA16F字节解释，不由此声明某个材质渲染档案支持该格式。
这些函数不验证几何或物理材质语义；正式 prepare 和来源封闭证明继续承担各自校验。

`environment=false` 明确生成默认一像素环境，Host 必须在正式准备前安装自己冻结的
环境；这不是已有 HDR 的共享或无成本继承。`environment=true` 则复制原线性像素。
复制出的几何和像素拥有独立数组，不能据此声称零复制或小 Draft 热路径已经接通。

## 验证范围

共享模块回归检查完整字段保留、复制布局与实际容量相等、额外槽预算、环境取舍、
取消和溢出；实验 Host 的原复制用例继续调用共享实现。
CPU/wasm 检查不证明正式 Recipe 光追生产器、GPU 调度或窗口已经接入。

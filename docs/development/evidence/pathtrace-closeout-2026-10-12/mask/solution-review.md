# Mask 单Pass收窄方案只读审查

基线 `5ba8932e`，审查4个生产文件的当前增量（摘要见同名JSON）。未修改仓库，未运行测试、GPU或UI。**未发现静态阻断；最终仍需原素材实际运行及有限遮挡回归。**

## 覆盖与深度推导

当前管线固定Depth32Float／LessEqual／Mask写深度、viewport[0,1]、clear1、主pass无深度bias、单采样、无stencil写入或occlusion query。

- hole输出depth1。已有depth<1时深度失败，颜色与深度不变；已有depth=1时写1仍相同。
- hole输出premultRGBA0，blend为srcOne、dstOneMinusSrcAlpha，因此颜色与alpha保持原目标。
- covered沿用原coverage谓词、shade输出（Mask时alpha1）与`input.position.z`。片元输入z本身就是插值后的viewport深度，不能再次除w；参见[WGSL builtin定义](https://www.w3.org/TR/WGSL/#builtin-values)。
- 后绘同深度／更后方几何穿hole仍按原深度规则通过，covered像素则保留正常实体遮挡；Blend仍后绘并按旧排序。深度比较和blend配置参见[WebGPU规范](https://www.w3.org/TR/webgpu/)。

上述等价仅指当前color/depth结果，不是任意管线上的discard通用替代。未来若加stencil写入、occlusion统计、反向深度或更换viewport约束，须重新审合同。当前无这些能力，不扩大本次范围。

## 增量核对

`Material.mask`取自已校验的uniform mode1，原uniform已参与材质签名与替换；它不把`material.blend`改true。bit128独立于现有1/2/4/8/16/32/64，Mask仍进opaque批次。只有Mask主入口选择`fs_mask`及premult blend，原depthWrite=true保留。Opaque／Blend仍是color-only `fs_main`与原blend状态。shadow family12去128，selection仍&3；没有额外pass／attachment／bindgroup或Trace改动。

共同shade helper保留原取样、coverage与数学，但显式frag_depth可能减少Mask early-Z收益；不得据此承诺性能提升。现有正常Opaque／Blend和alpha模式切换应以最少相关回归覆盖编译器与key接线。

## 最少必要退出检查

1. 原导入cutout、cutoff .6、原纹理／精确pin／UV，以实际Native和Web显示确认恢复。
2. 一个紧凑带孔前景＋有色后景fixture，背景先／后两顺序，覆盖旧depth<1及clear1两分支；更近opaque不得被覆盖，后方像素须穿孔可见。
3. 同fixture后绘Blend：hole可见，covered受实体深度遮挡；沿用原透明排序。
4. Opaque↔Mask↔Blend更新能重选key和depth行为；已有CPU／GPU回归可复用，不另造完整材质矩阵。
5. 新shader通过当前Naga／Native／wasm，既有shadow／selection合同无改；无需复跑未变Trace镜面／历史／SSS与344矩阵。

原样GPU失败和Root标准候选通过属于Root／执行代理证据，本审阅没有重新执行或提前宣布最终视觉通过。

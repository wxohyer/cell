# Scene UI 表面

Scene 的 UI 表面是拥有稳定 ComponentId 的组件。Inspector 可以选择项目 UI 资源、可选的固定版本
以及可选容器的 UiNodeId。逻辑尺寸决定 UI 的布局，世界宽度以米计，世界高度沿用逻辑高宽比。
分辨率倍数控制逻辑像素与表面像素之间的比例。应用候选之前，所有设置都在 Inspector 草稿中。

`source` 为空时可以先摆放实体。`node` 为空时展示完整 UI。独立模式按投影组件实例建立 UI；
共享模式为同一运行中的镜像提供显式名称。镜像应引用同一冻结 UI 版本并采用兼容的逻辑布局。
作者文档和发行描述保存资源身份及配置，运行时挂载、Widget 状态和设备纹理由宿主管理。

```json
{
  "source": { "asset": "asset:ac572b05-012b-5255-80bd-393243b0db96", "revision": null },
  "node": null,
  "instance": { "mode": "shared", "key": "Lesson" },
  "shape": { "type": "arc", "angle_radians": 1.0471975511965976, "segments": 32 },
  "logical_size": [640, 360],
  "world_width": 1.6,
  "pixels_per_logical_unit": 1,
  "interactive": true
}
```

平面使用 `{"type":"plane"}` 和两个三角形。圆弧围绕局部 Y 轴，弧长等于世界宽度，
两端向局部 +Z 方向弯曲。和 Scene Transform 一起，前面在中点朝向局部 +Z。
UV 按左上角到右下角从零递增到一。圆弧的显示与拾取使用相同的分段网格；从 UV 反查世界点时，
在相同三角形内计算重心坐标。捕获的鼠标射线离开边缘时，沿平面或圆柱继续计算坐标。
圆柱方位角按最后有效位置展开；近切或失交时，宿主可沿用最后有效位置直到释放。

### 模型材质贴图

在带模型网格的同一实体添加 UI 表面，并在 Inspector 的形状中选择模型底色、模型自发光或两者。
例如 `"shape": {"type":"model_material","slot":"base_color_and_emissive","primitive_index":0}`：

- `slot` 可取 `base_color`、`emissive`（省略时默认）或 `base_color_and_emissive`。
- `primitive_index` 为该实体投影中从 0 开始的绘制 primitive 序号；省略或 `null` 绑定该实体所有
  primitive。当前 Inspector 可选材质槽，应用时保留已有模型材质配置的 primitive 索引，不提供索引输入框。
- 使用模型自身几何，不额外生成平面或圆弧；`world_width` 不改变模型尺寸。正式光栅预览按帧绑定
  sRGB+mipmap UI 纹理，不改 Scene/Material 资源，也不声明光追支持。
- 交互由已呈现快照上的 `PickService` 三角射线命中提供 UV，钳位至 0～1 后映射到原 EUI 逻辑坐标。
  缺少 UV 的命中不触发 UI；初次命中查询跳过 Blend 材质，并使用材质的背面策略。模型没有平面／圆弧的
  UI→窗口反投影；不可把模型 UV 点击路径等同于 IME 候选定位或无障碍屏幕边界能力。

实现见 [纯作者配置](../src/ui_surface.rs)、[光栅材质绑定](../../render/src/three_d/scene.rs)与
[运行射线及反投影边界](../../player/src/scene/world_ui.rs)。

### 通用限制

每次投影最多 128 个可见表面。弧角为 0.01 至 π 弧度，分段数为 2 至 256。
分辨率为 1× 至 4×，物理目标单边至多 4096 像素，总计不超过 8 Mi 像素。
现有 Scene 半空间剖切作用于实例子树和表面拾取。普通网格的遮挡查询使用同一 Scene BVH，
并按实际材质决定哪些三角形参与阻挡。

发行和作者运行按确切资源版本准备 UI。浮动来源指向冻结的当前版本，固定来源指向提交的版本。
若选择的节点在该版本中已被删除，冻结编译报告该 UiNodeId。项目复制同时重映射 UI 资源和容器身份。

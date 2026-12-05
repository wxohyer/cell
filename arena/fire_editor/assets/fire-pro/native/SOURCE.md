# 原生舞台素材

`stages.glb` 从 [Fire Pro](https://github.com/dgreenheck/threejs-fire-pro) 提交
`c284f0b13ed2234752087b8dce24f0cb38854147` 导出，复用原项目的 12 个场景配方和场景资源。
模型、顶点 UV、法线、颜色、金属度、粗糙度、实例位姿及文字轮廓来自该版本。
地面材质使用原配方计算的 UV、混凝土漫反射、法线和粗糙度图。
共享库内的纹理和地面材质按场景引用，营火木柴和围石等同类实例共享模型数据。
导出时按 glTF 图像原点翻转需要翻转的贴图，分离的粗糙度图按 glTF 通道布局打包。
火焰文字采用网页版运行时的可见发射器材质。配方文件中的金属贴图材质用于被隐藏的占位模型。
原生 Fire 从同一舞台网格读取字形三角形，复用于火焰文字的表面发射和体素碰撞。
烟火与动画由原生 Fire 运行时驱动。天空预烘焙立方体在网页资源目录独立保存。

场景包包含 12 个同名 glTF scene。动态节点包含 `projectile-orb`、`moving-sphere` 和
`flamethrower-nozzle`，地面节点名为 `stage-ground`。
许可证及第三方素材归属见上级目录的 [LICENSE](../LICENSE) 与
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md)。

在 Cell 根目录执行下列命令可重新导出。需要 Node 24、FFmpeg 和安装了锁定依赖的 Fire Pro 源码。

```sh
node arena/fire_editor/scripts/export-fire-pro-stages.mjs \
  /Volumes/App/Github/threejs-fire-pro \
  arena/fire_editor/assets/fire-pro/native/stages.glb
```

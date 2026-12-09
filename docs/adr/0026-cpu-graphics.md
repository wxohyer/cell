# ADR-0026：CPU 二维绘制与 SVG 所有权

- 状态：Accepted（用户授权实施 G0–G4）
- 日期：2026-09-07
- 范围：[可缩放 SVG 实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/canvas-svg-implementation-plan.md)

## 决策

1. cell_graphics 拥有 CPU 二维 UiMesh、保序绘制协议、SVG 准备；依赖 math，不依赖 EUI/GPU。
2. G1 机械迁移旧 API、固有导出实现及调用方，保持数据布局和旧行为；G2 独立改进 SVG。
3. math 无反向兼容重导出；EUI 保留 SharedUiMesh、图集采样版本、retainer 和 Widget 导出。
4. SVG 共用严格规范化后端进入 graphics 后，cell_icons 依赖 graphics，替代 ADR-0025 中
   “不依赖其它 Cell crate”的首期限制。注册语义、包修订、资源预算和显式组合根装配继续有效。
5. 新矢量源坐标几何使用共享紧凑顶点/索引，保持来源与绘制数据分离；平移/主题不重新解析。
6. 抗锯齿选择局部 4x MSAA 后按原绘制位置合成；CPU 凸形羽化不能正确处理任意孔洞/自交。
   中间目标使用有界可复用 GPU 资源，预乘 resolve 颜色显式适配，不进入永久图标图集。
7. 复杂输入除输出上限外还限制展平规模/相交工作量。CPU spike 表明 255 段密集自交即使
   输出小于 0.6 MiB，冷三角化也可达到约 30 ms；不能将输出预算当作计算预算。

## 替代与限制

把 UiMesh 移入 render 会造成 EUI 依赖环；逐三角形羽化会出现内部接缝；全 UI 默认 MSAA
增加全屏资源成本。因此将几何准备与局部抗锯齿分开。GPU 视觉与成本必须在 G3 实测。
旧 SvgIcon 暂作兼容；三维数据和项目持久格式不在本批迁移范围。

# ADR-0027：三维领域、来源工具与课件特效边界

- 状态：Accepted
- 日期：2026-09-08

## 背景

用户批准按[实施步骤](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-plan.md)开工：旧可运行三维项目
仅为实验，直接退役，不保留API/效果兼容；建设Cell自己的资源格式、现代渲染和课件特效。

## 决策

- 建立cell_3d平台无关资源/场景/实例/特效语义，cell_3d_tools负责来源转换、生成与加工。
- render拥有设备、GPU资源、资源依赖图、三维和特效backend；UI保持已有有序绘制合同。
- ProjectSession/DB继续作为唯一持久资源、身份、事务、Revision、历史与恢复入口。
- 旧Playground、cell_app、render_demo及孤立三维API直接删除；正式Scene/Prefab的可用内核
  提取后直接更新调用方，不维持兼容re-export，不将GPU状态提升为作者文档。
- 气流/火焰先做可控教学特效，再接烟火/液面烘焙回放，再分期验证实时流体。
- 课程时间由宿主统一提供，机械与特效共享组内tick；暂停、单步、Seek、事件和多实例
  以明确合同执行。渲染视口不拥有模拟时间。
- 外部格式与引擎通过受控适配进入Cell规范资源，不作为Cell运行权威格式。

## 后果

不维护旧三维实验源码/API/示例文件兼容。基础数学、EUI通用动画、正式项目会话与UI
继续可用。大Blob、格式、运行、渲染分别小批提交与验收；平台和功能支持按实际证据发布。
本ADR采用设计方向，不能视为所有规划能力已经实现；当前状态见
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。

## 替代方案

拒绝将旧Playground改造成长期兼容层；拒绝在render直接解析来源文件并拥有项目资产；
拒绝第一版同时建设完整通用VFX图编辑器与工程级流体求解器。
资源细节见[三维体系](../architecture/three-d-asset-system.md)，效果见
[课件特效](../architecture/three-d-effects-system.md)。

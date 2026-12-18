# CellEditor PRD 待确认项清单

版本号：V0.1.0  
日期：2026-09-02  
状态：待产品与技术评审

本清单汇总以下文档中的 **[待确认]**、**[假设]** 和 **[高风险假设]**：

- [CellEditor 总 PRD](cell-editor-prd-v0.1.0.md)
- [UI Editor PRD](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/product/ui-editor-prd-v0.1.0.md)
- [Blueprint Editor PRD](blueprint-editor-prd-v0.1.0.md)
- [3D Scene Editor PRD](scene-editor-prd-v0.1.0.md)

评审时可以直接回答“全部按建议”，再单独修改例外项。

## 必须确认（阻塞开发或统一验收）

### 1. UI、Scene 与 Blueprint 的组合所有权

- **问题**：由 UI 引用 Blueprint、Blueprint 持有 UI/Scene，还是由独立组合关系持有连接？
- **默认建议**：UI、Scene、Blueprint 保持平级 Asset；由技术方案在 Root Cell/Composition、
  领域桥接或其它候选中确定实例所有权、连接方向和传输协议。PRD 不预先批准
  `Event → Command`、`Observation → Property` 等候选；只禁止跨资源读取私有节点。
- **必须保证**：稳定端点、类型校验、生命周期、跳转定义、保存重开、Diff 和 Undo。
- **影响范围**：三个子 PRD 的数据模型、运行时桥接、依赖图、编译器、Agent Action 和测试。

### 2. 二次函数的 2D 可视化宿主

- **问题**：曲线、顶点、对称轴和轨迹属于 UI Canvas、Scene 正交投影，还是新的编辑器？
- **默认建议**：不新增第四个编辑器；提供可复用 `Plot2D` 原生可视组件/Capability，由 Blueprint
  提供模型与 Observation，可挂载到 UI 或 Scene Host。
- **影响范围**：二次函数首个案例、UI Palette、Scene 投影、Native Contract 和 V1 验收。

### 3. V1 案例清单与科学精度

- **问题**：最终交付 4 个还是 5 个案例；内燃机、电动机、磁场要求教学示意还是科学计算精度？
- **默认建议**：4 个发布阻塞课件为二次函数（包含基础抛物线探索）、内燃机、电动机、磁场；
  独立的进阶抛物线课件作为第 5 个 Stretch。3D 案例定位为关键方向/阶段正确的教学示意，界面
  明确标记精度等级，不承诺工程仿真。
- **影响范围**：内容制作、学科审核、算法/物理依赖、资源预算和发布风险。

### 4. V1 交付、权限与运行时数据

- **问题**：老师如何把课件交给学生；学生能否改结构；Play 中的变化是否写回作者 Scene/Blueprint？
- **默认建议**：V1 交付带 Checkpoint 的 `.cell` 项目；学生默认进入只读 Learning Mode，可复制为
  个人实验副本；Play 状态全部临时，Reset 在 Play 内重建老师基线，Stop 退出并返回进入前的
  Clean/Dirty 编辑状态；不提供 Apply Runtime Changes。
- **影响范围**：Lesson Manifest、权限、项目分发、Undo/Redo、运行一致性和学生数据安全。

### 5. 首发平台、目标设备与交付时间

- **问题**：V1 正式验收平台、Mac 参考机型、Web/Windows 门槛和目标日期是什么？
- **默认建议**：macOS Desktop 作为完整功能、性能与视觉首验；Web 完成真实浏览器核心闭环；
  Windows 保持编译和平台契约兼容，随后补实机验收。目标日期由产品负责人补充。
- **影响范围**：输入、GPU、持久化、性能基线、测试矩阵、内容预算和里程碑。

## 建议确认（影响体验完整度）

### 6. UI Host 与虚拟摇杆范围

- **默认建议**：V1 支持课件页和 2D/3D Scene 的 Screen-space Overlay；World-space UI、正式多点触控
  摇杆和输入映射进入 V1.1。V1 可以用自定义控件证明摇杆外观与单指状态，但不宣称完整游戏输入。
- **影响范围**：UI/Scene/Render/Input、多点手势和跨平台测试。

### 7. UI Definition 的最小公开 Contract

- **默认建议**：类型化 Parameter、Event、Command 和一个默认 Content Slot；不做多命名 Slot、
  继承、Variant 或 Unpack。
- **影响范围**：UI schema、Instance Inspector、Blueprint 绑定兼容性。

### 8. UI Instance 的版本策略

- **默认建议**：项目工作期跟随兼容的当前 Revision；Project Checkpoint 固定一组版本；公开端点
  删除或改类型时进入 OverrideConflict，不静默丢弃覆盖。
- **影响范围**：同步、依赖、迁移、保存和恢复测试。

### 9. Blueprint V1 Graph 类型

- **默认建议**：Public Function、Query、Task/Command、Event Handler；普通函数支持本地有界递归，跨资源调用仍按[蓝图规则](blueprint-editor-prd-v0.1.0.md#352-v1-产品模型)校验。
- **影响范围**：Definition schema、节点库、编译器、调用栈与运行时。

### 10. Blueprint 安全类型转换

- **默认建议**：必须显示转换胶囊或显式 Convert Node，禁止无提示隐式转换。
- **影响范围**：连接规则、图可解释性、视觉和测试。

### 11. Blueprint 运行时编辑

- **默认建议**：Running/Paused 期间锁定结构编辑，允许导航、查看和调试；Stop 后再改，不做 V1 热重载。
- **影响范围**：运行 Revision、调试一致性、Undo 和实现复杂度。

### 12. Blueprint 吸附/排斥动效参数

- **默认建议**：24 logical px 吸附半径、约 160 ms 动效；Reduce Motion 使用无位移轮廓/图标/文字。
- **影响范围**：视觉稿和交互验收，不阻塞领域模型。

### 13. Scene Path 的最小模型

- **默认建议**：开放/闭合 3D Bézier 链，稳定控制点，Auto/Free 切线，方向显示和一个物件运动预览；
  不做完整 Timeline。
- **影响范围**：Path schema、Gizmo、Blueprint Command、磁场/机械案例。

### 14. Scene 选择与 Prefab 深度

- **默认建议**：V1 单选和单物件 Gizmo；Prefab 支持来源、实例和基础 Override；多选、框选、群组 Gizmo、
  Unpack、嵌套和 Variant 后续。
- **影响范围**：选择模型、Transform 轴心、Prefab 冲突和测试量。

### 15. Agent V1 的可验收切片

- **默认建议**：核心 schema、接口和验证测试必须完整；Stub/固定任务尽量跑通
  `observe → proposal → dry-run → apply → diff → undo`，但端到端链路、真实模型、网络和聊天 UI
  均不阻塞 V1。
- **影响范围**：安全、网络成本、Agent UI、自动化验收和排期。

### 16. V1 性能规模

- **默认建议**：
  - Blueprint：1,000 节点、2,000 连线、20 个跨资源调用；
  - UI：单 Definition 1,000 节点、嵌套深度 64；
  - Scene：1,000 Entity；
  - 直接操作目标 60 FPS，输入反馈 P95 < 50 ms。
- **影响范围**：LOD、缓存、Snapshot 分页、Fixture 和验收设备。

### 17. 可用性试点样本

- **默认建议**：至少 3 名老师和 15 名初中生；学生首次任务不给外部培训，只允许产品内引导；
  记录完成率、首次反馈时间、错误点和 1–5 分继续探索意愿。
- **影响范围**：成功指标的可信度与 V1 是否可发布。

### 18. 视觉基线

- **默认建议**：沿用 VS Code Workbench 的空间组织、UE Blueprint/UMG 的专业编辑心智和 Unity Scene
  的轻量层级；Cell 自己使用更大胆的游戏感反馈、动效和知识可视化，不复制任何一方皮肤。
- **影响范围**：三套视觉稿、动效令牌、长期可用性和学生吸引力。

## 可后续补充

### 19. 遥测启用策略

- **默认建议**：试点环境显式同意后启用；学生项目内容和身份永不上报；学校部署可完全关闭；
  只采集稳定事件、规模分桶、时长分桶和错误码。
- **影响范围**：隐私说明、数据平台和试点分析。

### 20. 独立导出与发布

- **默认建议**：V1 只保证 CellEditor 内 Learning Mode 和 `.cell` 项目分享；独立应用、签名课件包、
  云分发和远程项目在 V2 单独评审。
- **影响范围**：打包、更新、权限、离线分发和平台发布。

### 21. 多语言、屏幕阅读器和课堂大屏专项

- **默认建议**：V1 先保证键盘、语义状态、高 DPI、非颜色反馈和 Reduce Motion；多语言、完整读屏认证、
  触控大屏与无障碍专项在试点反馈后规划。
- **影响范围**：控件规范、课件模板和测试设备。

### 22. 需求证据补充

- **高风险假设**：现有教育工具“针对性不足、表达能力弱或上手困难”尚缺正式证据。
- **默认建议**：在 V1 视觉实现冻结前访谈 5–8 名老师、观察 8–12 名学生完成现有替代工具任务，
  记录当前路径、失败点、替代成本和真实使用频率。
- **影响范围**：产品定位、功能优先级和成功指标，但不阻塞本轮 PRD 评审。

### 23. 教师创作时长

- **默认建议**：教师基于模板在 120 分钟内完成二次函数课件；该值先用于试点，不作为开发单测门槛。
- **影响范围**：模板深度、引导、内容工具和可用性测试。

### 24. 未成年人、AI 与遥测合规 Gate

- **默认建议**：校内或公开学生试点前必须完成隐私、未成年人、诊断上传和 AI 上下文范围评审；
  未完成时只允许内部、无学生身份、遥测关闭的开发测试。
- **影响范围**：试点资格、默认设置、隐私说明和数据平台。

### 25. 日历发布日期

- **默认建议**：当前不承诺具体发布日期；以四份 PRD 的 P0 验收、4 个发布阻塞案例和合规 Gate
  完成为发布条件。产品负责人确定团队产能后再补日历日期。
- **影响范围**：路线图、资源配置、外部沟通和内容制作。

## 标记来源映射

| 来源文档 | 主要标记对应问题 |
| --- | --- |
| CellEditor 总 PRD | 1–5、15–18、22–25 |
| UI Editor PRD | 1–2、6–8、16、18–21、24 |
| Blueprint Editor PRD | 1、9–12、15–18、20、24 |
| Scene Editor PRD | 1、3、5–6、13–16、18–21、24 |

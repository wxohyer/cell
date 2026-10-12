# 最终候选04／有限C5只读复核

基线`5ba8932e`上的冻结Mask修复与最终文档。**未发现剩余审阅阻断**；Root最终检查与提交后clean tree收据仍按实际终态登记。本代理没有运行Cargo／GPU／GUI或修改源码。

## 原件与身份

- mask归档清单32项逐SHA全部相符，原样失败log／PNG也已纳入；原失败未被成功记录覆盖。
- 五个冻结源文件与当前工作树、Native构建输入清单、Web构建源摘要全部相符；Native build-inputs清单本身SHA也符合构建记录。
- Native两个实际包binary均重算一致：Raster `28e0004f2ea8bcd6953de58e0f6cc802d3073165fe39b974c19289a619d4e950`；Trace `172b00976ab6bd00cf3f1dd3a5407a764715c40048afd7bb86d2baa576a0c142`。
- Web当前dist全部7文件逐SHA相符；运行收据列出的截图全部重算一致。
- 直接查看归档Native／Web重开截图，两者均显示绿色Mask覆盖区域和孔洞，.6截断值可见；Native固定引用、Web浮动Image1，与各自收据一致。本审阅没有据此推断Native／Web逐像素一致。

## 文档结论

曾发现当前总进度首段仍写Mask调查中，Root已更新为有限C0–C5完成；原RT0–RT9整份计划仍明确未完成。README、收尾执行记录和候选04说明的范围一致：可选光追核心与RenderRecipe出图基础版。

Native04 feature-on仅实际重开Raster材质，没有冒称新Trace数值作业。Web04来自IAB，正式导入保存后重开；Save no-change因为导入已持久化的情况原始收据记录清楚。Native exact pin／UV.125与Web floating／UV0分开记录；没有新Web贴图引用编辑结论。物理device loss、完整CPU／RSS／SDK、GUI实时撤权、通用视口Trace／Compare／GUI OIDN／批量／Bake继续保持限定或后续状态。

当前材质表保留optional无图Sheen Approximate，不把实时近似提示当导入Exact。原镜面3e−7、历史零ULP、SSS门继续通过未改组件摘要复用；Mask修复仅Raster，不伪称候选04又执行完整数值矩阵。

## 剩余交付动作

Root完成最终docs/env/deps/diff收据，并提交此次修复和有限发布文档；只有提交后实际git status清洁时才宣称clean tree。没有其它待新增的矩阵或底层研究要求。

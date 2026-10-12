# Mask 最终测试断言只读审查 01

基线`5ba8932e`，测试文件SHA256：`9684c211d103f4701d1a02a01c2e5e83fd552c651bfb78d3f760bb65a4c83c2e`。没有运行Cargo、GPU或GUI，没有修改源码。

**当前未发现静态阻断。** 两项确定的测试/归档缺陷已经修正：输出env完全optional；HDR25次render使用唯一语义名，原sphere只写一次，最后核实render数量与名单一致。背景/front-only/laterBlend新增>100红像素，主体>100绿像素，等值比较不能靠两张空图通过。

## 接线与非空性

- 从已提交原GLB读取实际PNG，并断言2×2完整棋盘字节；原cutoff读取后断言.6，UV=.125保留。PreparedResources用修改后的descriptor/block和新cache重建，不复用旧1×1准备产物。
- variant更新root revision、materials和current_versions。subject材质ID继续由encode_source映射到新的display_version，纹理引用仍在相同已闭合输入内。
- layered先准备再修改同一StudioGeometry，后续shape/ground/model相同，不会被重新创建。neutral exact版本由StudioSource正式resolve/material处理。
- 两draw是同一geometry clone，cast_shadow/geometry相同；BatchKey先比较material，neutral资产ID取极小／极大并显式断言相对subject顺序，因此确实覆盖两种opaque批次顺序。
- baseline使用alpha0、不写深度的Blend保留有效subject绑定。删subject会触发正式source拒绝，所以此处没有靠无效来源绕过验证。

## 断言覆盖

| 目标 | 实际约束 |
| --- | --- |
| 原Mask显示 | 原.6绿色主体>100像素 |
| 全部孔洞 | 与alpha0 Blend地面图逐字节相等；无地面时全图同一背景色 |
| 后景／两批次顺序 | 背景红像素>100；Mask与binary Blend全图逐字节相等；全裁剪Mask与真实背景全图相等 |
| nearer opaque | front-only红像素>100，front+Mask与front+alpha0Blend全图相等，两顺序 |
| coplanar | 红先画时covered绿色>100；红后画时全图等于红参考，保持LessEqual覆盖顺序 |
| 后绘Blend | 真实Blend参考红>100；按独立Mask图的covered/背景像素选择前景或真实后Blend，组成expected，全图逐字节比较 |
| mode更新 | 原complete Draft GPU同一preview执行Blend→Mask，变化>200像素；恢复与Cancel逐位比较保留。另CPU key测试检查三模式及现有位不冲突 |

`assert_pixels_eq!`最后直接比较整个Vec，含长度；zip仅用于错误计数，没有放宽相等门。当前fixtures和assertions没有发现空跑路径。图像读取在stream settle、有效target、真实submission、map/poll后进行，所有结果alpha255检查仍在。

已有IOR1.7旧Unsupported断言改为当前支持的正例，并以texturedSSS保留Unsupported负例，与当前材质支持域一致。它没有改变Mask阈值或图像比较门。

本结论不等于最终GPU执行通过：已只读核对最终`mask-depth-gates-final.log`：Apple M4／Metal，实际目标1 test通过、0失败、两顺序日志均在；测试终点25 render计数断言成立。冻结5源摘要全部与当前相同，seal SHA为`259bfd48ea6d3bb15f8b3a2faa12e02ffeea373a84d416ae59adac37f4230eca`。此测试是原纹理的sphere／叠层受控回归，Root仍需原导入模型Native/Web实际验收。无需扩大case矩阵。

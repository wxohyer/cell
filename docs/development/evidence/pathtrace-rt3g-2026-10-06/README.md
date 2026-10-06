# RT3g 固定维度与渐进 Sobol 档案

2026-10-06，基线 `8c563cdf`，Apple M4／Metal。只改变采样地址与策略，不改变 BSDF、
光源 radiance、PDF／MIS、纹理与显示曲线。

## 地址与预算

键为 pixel XY、当前 pixel sample index、用户 seed，不含目标SPP、epoch、tile、width或时间。
相机0–1；第b次反弹的NEE为8+16b…11+16b，BSDF为12+16b…14+16b，roulette为16+16b。
其余保留，32次反弹内固定，分支不再前移随机维度。相机邻接射线沿用同一jitter。
primary、NEE shadow、continuation alpha、receiver及其shadow使用单独地址域；透明候选再
加入instance／triangle身份。alpha始终counter hash，不消费beauty维度。

两档为 `counter-hash-v1` 与 `sobol4-shuffled-scrambled-v1`。四维组用同seed重排index，
再用逐维seed scramble值；组seed不含index。任意SPP均可停止，目标增加继续原前缀，
不以最终SPP进行排列或强制凑完整网格。高24位转换确保[0,1)。

构造依据[Burley 2020](https://jcgt.org/published/0009/04/01/paper.pdf)，四维方向数核对
[作者补充资料](https://jcgt.org/published/0009/04/01/suppl.zip)。WGSL自行实现，没有执行
下载的C++／Python程序。512字节方向数作为shader常量，Parameters16×vec4=256字节，
不增加每像素／每样本数组或storage槽；现有预算按实际size收费，Prepared纹理输入档案不变。
采样版本枚举必填，缺失或未知值拒绝；GUI／CLI／快照共用TraceSettings，Renderer档案更新。

hash-based伪随机scramble不等于理想独立Owen随机化；域分离不证明统计独立，32位hash
可能相关或碰撞。默认保留counter对照，不根据名称承诺普遍无偏、收敛速度或视觉收益。

## 实际验证

- 生产WGSL与独立CPU wrapping整数参考：262,084个地址逐bit一致，覆盖两档、u32极值、
  维度0–519、domains极值和高24位float端点0／1−2^-24。
- 512地址逆序、重复、插入其它域后保持；18配置验证2^1…2^10前缀，四个1D边缘与
  前两维全部binary矩形网格。没有把它解释为整个积分器的均值／误差保证。
- 真实Job两档：16→64与直接64、同seed重建逐浮点bit相同；部分sweep暂停、冻结两次、
  tile127→509恢复与tile1024一致。只覆盖公开线性分块，不声称任意tile重排或跨GPU逐位相同。
- 灰／透明背景、透视／正交、Blend遮挡场景，receiver开关不改变beauty／alpha／guides，
  且存在实际被遮挡和未遮挡照明。原有Job、生产shader、选光PDF与参数严格往返另验。
- 独立解析真实Job：白金属／非金属、7档roughness跨delta阈值、正入射白炉；单／双层
  Blend，alpha=.25/.5/.75，目标 `1-(1-a)^n`。两档各8seed，不使用高SPP图作真值，
  RGB与coverage逐bit等值避免重复乘alpha。320个小图seed-run全部通过，容差.005+6SEM；
  [108行均值／SEM](analytic-measurements.json)观测最大绝对差.001841。
  仅正入射／常量发光透明层，不代替所有法线／角度、遮挡、复杂纹理或物理无偏证明。

## 三算法图像测量

归档的dynamic-consumption执行文件保留SHA；与新counter及新Sobol分别比较。固定Cornell、
Rover／HDR、128²、16／64／256SPP各8seed，1024SPP seed701分别作有限参照，共150次串行。
不降噪，不改变输入；三参照平均仅是共同参照，不是物理真值。原始HDR报告均值SEM、
跨seed逐像素方差、各自／共同参照MSE。预声明64SPP seed81六张原PNG，不挑最优seed。

150/150成功，来源与运行期间binary摘要保持：[运行清单](manifest.json)、
[完整测量](quality-measurements.json)、[运行程序](run-quality.py)、[统计程序](measure-quality.py)。
方向数来源与摘要见[凭据](reference-record.json)，归档数值为[四维表](directions4.json)。

| Sobol 相对同地址 counter，全图线性 RGB | 16SPP | 64SPP | 256SPP |
| --- | --- | --- | --- |
| Cornell 跨seed逐像素方差变化 | +14.5% | -22.4% | -31.6% |
| Cornell 共同参照 MSE 变化 | +15.1% | -21.4% | -27.6% |
| Rover 跨seed逐像素方差变化 | -23.8% | -34.8% | -47.8% |
| Rover 共同参照 MSE 变化 | -24.0% | -34.7% | -44.5% |

固定地址counter相对旧dynamic：Cornell方差约-.4%/+2.0%/-11.2%，Rover约-65.1%/-23.8%/+1.7%。
它同时改变了seed/address组织与随机样本，不能解释成单一代码重排的收益。
Cornell256SPP的Sobol−counter平均亮度差-.000171、配对SEM .0000615，约2.8SEM；
其余对照均值差较小。8seed有限测量不证明无偏；另用解析场景检查，而不是用自身参照掩盖均值差。
Cornell16SPP退化保留，默认counter不变。

| 64SPP seed81 原始 PNG | 旧 dynamic | 固定 counter | Sobol |
| --- | --- | --- | --- |
| Cornell | ![dynamic](cornell-dynamic-64.png) | ![counter](cornell-counter-64.png) | ![Sobol](cornell-sobol-64.png) |
| Rover | ![dynamic](rover-dynamic-64.png) | ![counter](rover-counter-64.png) | ![Sobol](rover-sobol-64.png) |

## Native 与严格回放

真实窗口切换独立随机→Sobol，原64SPP重新从17/64推进到64/64；相机／来源保持。
Rover256²64SPP关闭OIDN，实际系统Save面板导出[配方](native-sobol-recipe.json)与
[原始PNG](native-sobol-raw.png)。CLI严格回放，[PNG及重导出JSON逐字节相同](native-cli-equality.json)。
旧M24配方缺必填采样版本，明确退出1且未创建PNG，不默认为新算法。
显示修改／导出后GUI计时包含空闲，不能当GPU耗时；CLI单次wall约3.28秒也不作跨应用倍率。

![实际按钮与导出完成](native-sobol-export.png)

参数5项、整数GPU1项、Job新增5项与原16项、生产选光PDF1项、shader1项、Arena89项及
显式Native5项通过。Native／feature-off／root与Arena wasm分别记录，wasm编译不是Cell Web。
初次误用不存在的shader test target、一次filter筛选0项已纠正，并实际运行未筛选shader1项；
原始失败／0项输出保留，不当通过结果。
150次量化执行文件在最后仅添加MC regression说明注释之前构建；采样算法相同，最终
Native／CLI回放使用同一当前shader摘要版本。每个执行文件摘要保留，不把git标签替代binary身份。

8seed、固定镜头及有限参照不能证明运动闪烁、所有Mask／Blend场景、复杂法线或普遍画质改善。
正式Scene和其它GPU后端、完整Native/Web门禁仍需各自验收。

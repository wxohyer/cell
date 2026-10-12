# V05a 正式发光强度caller端点独立复核

只读5份endpoint-evidence、Input.cell发布状态、原源GLB、双report/EXR；未运行GPU/Cargo/renderer，未改source。复用已有glass QA read_exr.py，不新写decoder。SHA与逐项结果见independent-review.json。

## 结果

5case×2ABI共10Job、2,560 RGBA pixels逐位一致、0ULP；各图16²/1SPP、invalid0、三scope verified、pending0，双ABI EXR全部字节相等。从实际GLB独立解析factor/strength/default1，f64乘一次再f32窄化，与每个实际EXR像素与evidence预期同时吻合，没有只复述stdout。

case为default-one、zero、523.258白色、12048.2彩色与523.258白纹理。真实Texture是1×1RGBA8全255、sRGB Emissive/RGB/UV0，线性倍率1。非白colored纹理只有CPU caller，未混成GPU证明。

## 项目与身份

HEAD指向的publication catalog/session CAS全部hash核对；不能用初始空catalog.json作为当前作品。Project/PR5、clean workingcopies、savedRecipe revision/hash、完整definition、Model pin、Material HDR、ImportRecord Exact无loss逐项成立。source snapshot chunks重组与source.glb全部字节相同，reported sources asset/revision/hash集合与真实目录解析吻合。

Recipe固定pin Model；Model Material槽与Texture绑定本身浮动，在同PR5冻结为报告具体revision，不能写成作者显式pin。ImportRecord material baseline另有精确revision对应。

真实EXR为FLOAT32/uncompressed/scanline、scene-linearRec709、associatedA1、display未应用。各新输出leaf仅image.exr/report.json、无partial。实际test在原调用前断言随机新leaf不存在，再次同leaf拒already exists；successful test覆盖断言，现产物不单独制造过去不存在的时间证明。

正式保存/重开限Command与readonlySession；test另核history/author bytes保持。本审计复核已发布CAS与最终内容一致，不授GUI操作。

## 仍未授范围

直接可见黑周围的不透明QA发光面只授单SPP来源语义：strength只乘一次/无clamp。Veach名复用其数值，不等于原复杂Veach场景受支持。原镜面64SPP与v7/v8历史Pixel80门由Root独立继续，不放宽或借本页关闭；不授复杂输运/收敛、非白纹理GPU、其它后端或完整计划。

# V06a.1 原运行门的独立后处理复核

本次只读取Root实际完成的原件和日志；不运行Cargo/GPU，不编辑源码。保留runtime-review02原件，本03只修正历史诊断取下标：count依次为sample/epoch/invalid/flags，invalid_count_sum使用count[2]；02误取count[1] epoch。8对全部80字节逐byte等价不受该诊断字段错误影响。

- final-source12个Rust文件SHA与当前源精确相同；正式CLI封存binary SHA重算一致。
- Root历史/emissive/pendingcancel三项各实际1test通过、exit0，原日志SHA一致。
- 历史2 ABI×4 case共8对：独立按每96byte存储record前80byte重投影，全部等于当前80字段文件及旧kernel原件，0不同byte/0 ULP；不是忽略count/guides字段的beauty比较。
- 原64²/64SPP正常镜面：两ABI共8192pixel重算maxAbs=2.384185793236071e-8≤原3e-7；alpha=1/finite/invalid0/pending0/validation=true。完整EXR两ABI字节一致且与V05P observed02 SHA相同，源project全部文件仍与preregister逐SHA一致。
- 本轮日志明确打印的5个fresh GLB fixture×两ABI，共10EXR/2560pixel：从真实GLB重新解读factor与默认/显式strength，独立f64乘积再窄一次f32，逐RGBA bits全部0 ULP。SourceGLB/SHA、图像/报告SHA、实际ABI/Metal、三scope、min/max/mean/completed1SPP、invalid0/pending0全部一致。两ABI各case全EXR字节相同。
- 实际pendingcancel/admission/error回归保持原源码断言并已终态通过；后处理不再模拟取消或制造时序。

完整数据、原件路径、hash、samplecount值与报告检查见同名JSON。原独立uncompressed FLOAT EXR reader与Rust test decoder不同实现，reader SHA记录。

这些是正常镜面/直接发光源的限定解析端点和原历史字段回归；单SPP不替代64mirror/8seed/16–64–256质量门，不授完整Veach、RT5或全RT0–RT9。11项managed CPU Missing和Windows/Linux/Web实际运行仍独立开放。

# 静态 GLB 预览转换

供 [Raytrace](../../README.md) 的 Native 加载 worker 使用。源模型只读；派生 GLB、
诊断与失败日志由宿主写到本机生成物目录（本工作区统一为 `/Volumes/App/codex` 下的任务缓存），不上传文件、不请求远程 URI。
转换后的字节仍交由现有 `cell_3d_tools` 规范导入器校验。

## 安装与单独运行

Node.js 22 或更新版本；依赖版本和完整性锁定在本目录 package-lock.json：

```bash
npm ci --prefix arena/raytrace/tools/gltf-prep --no-audit --no-fund
mkdir -p /Volumes/App/codex/Cell-raytrace-qa/gltf-prep
node --max-old-space-size=1024 arena/raytrace/tools/gltf-prep/convert.mjs \
  /absolute/source.glb /Volumes/App/codex/Cell-raytrace-qa/gltf-prep/preview.glb 512
```

末参数仅接受512／1024／2048／0，表示最大贴图边长；`0` 表示保留原始尺寸，仍受总 texel 预算限制。GUI 默认 512；
降低分辨率会减少纹理细节，诊断会明确记录。转换保留材质槽位、PBR 因子、Alpha Blend/Mask、
色彩贴图的 sRGB 与数据贴图的线性解释；不会把不支持材质改为 Opaque。

## 流程与边界

1. 限制输入为内嵌 GLB 2.0，拒绝所有外部/data URI、未知扩展、动画、蒙皮与 morph。
2. 通过官方 glTF Transform NodeIO 和 Draco/meshoptimizer 解压几何；quantization 转浮点。
3. 缺失切线时先 unweld，再通过官方 MikkTSpace 生成；不减面、不改变三角形拓扑。
4. 按color／normal／data逐槽拆分共享图，保留TextureInfo。Color先解sRGB再面积box、编码回sRGB；normal／data／alpha线性box。WebP转PNG，普通PNG/JPEG未缩小时保留编码。未知extension引用需要缩放时明确拒绝；原尺寸保留引用交由正式导入器验证。
5. 写出自包含 GLB，保留材质语义；规范导入器仍可能拒绝不支持的扩展或材质。

Rust 入口为 `prepare_model(path, cancelled)`，返回 `PreparedModel { bytes, diagnostics }`；
可选入口 `prepare_model_with_texture_limit` 调整最大贴图边长。Native 模块由宿主接入；Web
不启动进程。可通过 `RAYTRACE_NODE` 指定 Node 可执行文件，缺少依赖时返回具体安装命令。

缓存键包含规范源路径、源内容 SHA-256、策略、贴图上限、转换脚本、package.json 与 lockfile
内容摘要。worker 把本次读到的字节快照交给转换进程，避免源文件变化导致缓存键与内容不一致。
缓存读取校验输出 SHA-256。取消、超时和错误路径均终止并回收子进程、清理临时文件；完整日志保留。

预算：输入/输出各 64 MiB、声明/转换后 accessor 128 MiB、20 万三角形、256 张纹理、
每张输入纹理最多64Mi texels；输出base每张≤16MiB、尺寸≤16384、用途变体≤256张，
输出用途完整mip链累计6Mi texels（另为HDR留2Mi）。缺省minFilter与正式导入器一致，不启mip。
总预算超额拒绝，不静默降低档位；正式prepared仍按实际用途链与HDR共同校验8Mi。
Node JS heap 1024 MiB、Rust 宿主转换 120 秒、日志 1 MiB、缓存目录约 2 GiB。
JS heap 上限不等于进程总 RSS 上限；Draco/WASM 与图片解码有各自临时内存。
达到缓存上限时返回清理提示，不删除源文件或自动清理其它目录。

## 早期v1转换记录（不代表当前算法）

NASA `models/nasa-m2020/Perseverance.glb`：199307 三角形、29 材质；
23 张 WebP 转 PNG，13 张缩小，4653568 texels；25 个带法线贴图且缺切线的 primitive
生成切线。输出 30676580 字节，保留原来 2 个 Alpha Blend 材质。
此记录是转换验证，不代表最终渲染效果验收。

## 官方 API 参考

- [NodeIO 与扩展依赖](https://gltf-transform.dev/modules/core/classes/NodeIO)
- [MikkTSpace tangents](https://gltf-transform.dev/modules/functions/functions/tangents)
- [纹理转换](https://gltf-transform.dev/modules/functions/functions/textureCompress)

实现还核对了锁定版本安装包的 `functions/src/tangents.ts`、`unweld.ts`、
`texture-compress.ts` 与 extensions 的解码入口。

## RT3d验证

`node --test arena/raytrace/tools/gltf-prep/convert.test.mjs`覆盖面积box、共享多槽、TextureInfo、
四档尺寸、原始PNG字节、输入不变、用途完整链拒绝、缺省sampler预算和未知extension引用保护。
[真实Native结果](../../../../docs/development/evidence/pathtrace-rt3d-2026-10-06/README.md)
包含512档原始NASA Rover、四档带源相机fixture的严格配方重放；未证明所有纹理细节或运动画质。
Normal box保留编码向量均值，不增加方差／roughness补偿；alpha独立线性平均，无Mask coverage补偿。


## RT6 原始参数与图片精度

`gltf-prep-v4` 在NodeIO前对白名单内的原始IOR／Specular payload、两种TextureInfo及
`KHR_texture_transform`做形状、有限数值、合法范围、索引／effective UV校验。未表示成员或
嵌套扩展明确拒绝，不能先由SDK过滤成看似支持的输入。

写出前确认原material对象数量和顺序没有变化，再恢复原始合法IOR、weight、color及两张
TextureInfo的数值。恢复保留SDK因color/data拆分后得到的新texture index，不把原index写回。
这防止SDK用近默认epsilon省略`[1.000001,1,1]`一类有效因子；精确signed-zero写出要求当前
Node提供`JSON.rawJSON`，不支持时明确报错。重建仅修改JSON chunk，BIN内容保留。

缩图／WebP转换只接受8bit输入；RGBA16 PNG不会静默转RGBA8。未缩图PNG仍保留原始
编码与位深，正式importer再按既有precision policy返回Unsupported。没有增加16bit材质支持。
原始JSON回归直接在GLB chunk中写入待测值，避免先经过SDK writer而把错误藏在fixture里；
覆盖近默认f64、未知字段／无效形状、texCoord override、signed zero和specular-only RGBA16。
未缩图16bit的正式导入器边界回归将在关联Core切片中单独登记。

## 发光强度来源保留

`KHR_materials_emissive_strength` 在 NodeIO 前检查有限非负强度、原 factor 与有限乘积，
乘积溢出或正乘积下溢为零、未知成员和 Unlit 组合拒绝。写出时恢复原 emissiveStrength／emissiveFactor 数值与
原 required 声明，保持两者分开；正式 importer 才乘一次写入现有 HDR emissive。
中性／近默认数值、signed zero 和零强度不因 SDK 默认省略而丢失。
这不新增 shader 或材质 schema，也不吞掉 transmission／volume；发光强度 Exact
不表示 Veach 整场景或其它材质扩展已经支持。

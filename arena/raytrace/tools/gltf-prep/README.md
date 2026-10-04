# 静态 GLB 预览转换

供 [Raytrace](../../README.md) 的 Native 加载 worker 使用。源模型只读；派生 GLB、
诊断与失败日志写到 `arena/raytrace/target/asset-cache/`，不上传文件、不请求远程 URI。
转换后的字节仍交由现有 `cell_3d_tools` 规范导入器校验。

## 安装与单独运行

Node.js 22 或更新版本；依赖版本和完整性锁定在本目录 package-lock.json：

```bash
npm ci --prefix arena/raytrace/tools/gltf-prep --no-audit --no-fund
mkdir -p arena/raytrace/target/asset-cache
node --max-old-space-size=1024 arena/raytrace/tools/gltf-prep/convert.mjs \
  /absolute/source.glb arena/raytrace/target/asset-cache/preview.glb 512
```

末参数为最大贴图边长；`0` 表示保留原始尺寸，仍受总 texel 预算限制。GUI 默认 512；
降低分辨率会减少纹理细节，诊断会明确记录。转换保留材质槽位、PBR 因子、Alpha Blend/Mask、
色彩贴图的 sRGB 与数据贴图的线性解释；不会把不支持材质改为 Opaque。

## 流程与边界

1. 限制输入为内嵌 GLB 2.0，拒绝所有外部/data URI、未知扩展、动画、蒙皮与 morph。
2. 通过官方 glTF Transform NodeIO 和 Draco/meshoptimizer 解压几何；quantization 转浮点。
3. 缺失切线时先 unweld，再通过官方 MikkTSpace 生成；不减面、不改变三角形拓扑。
4. WebP 转 PNG；超限贴图按宽高比缩小；普通 PNG/JPEG 未缩小时保留原始编码。
5. 写出自包含 GLB，保留材质语义；规范导入器仍可能拒绝不支持的扩展或材质。

Rust 入口为 `prepare_model(path, cancelled)`，返回 `PreparedModel { bytes, diagnostics }`；
可选入口 `prepare_model_with_texture_limit` 调整最大贴图边长。Native 模块由宿主接入；Web
不启动进程。可通过 `RAYTRACE_NODE` 指定 Node 可执行文件，缺少依赖时返回具体安装命令。

缓存键包含规范源路径、源内容 SHA-256、策略、贴图上限、转换脚本、package.json 与 lockfile
内容摘要。worker 把本次读到的字节快照交给转换进程，避免源文件变化导致缓存键与内容不一致。
缓存读取校验输出 SHA-256。取消、超时和错误路径均终止并回收子进程、清理临时文件；完整日志保留。

预算：输入/输出各 64 MiB、声明/转换后 accessor 128 MiB、20 万三角形、256 张纹理、
每张输入纹理最多 64 Mi texels、输出纹理累计 6 Mi texels（另为 HDR 留 2 Mi）、
Node JS heap 1024 MiB、Rust 宿主转换 120 秒、日志 1 MiB、缓存目录约 2 GiB。
JS heap 上限不等于进程总 RSS 上限；Draco/WASM 与图片解码有各自临时内存。
达到缓存上限时返回清理提示，不删除源文件或自动清理其它目录。

## 本次实际转换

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

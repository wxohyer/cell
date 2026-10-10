# RT6 原始来源与迁移反例

这些文件是可版本化的小型回归证据，不是可继续接受的旧profile兼容入口。
SHA-256见[manifest](manifest.json)。

- `gpu20-materials-*-v2.json` 由完整旧提交`0cb9357949174e67c68be4935252d35fe7d8f72b`
  的`SnapshotCapture::freeze_with_abi`与`encode`实际生成。只在生成物archive加CPU测试调用既有
  `snapshot::tests::loaded/capture`，未修改旧production、header或JSON。旧producer已实际decode
  两份原文件通过；当前版本必须直接拒绝，不能篡改profile后回放。原生成日志归档于
  `/Volumes/App/codex/Cell-raytrace-qa/rt6/ior-specular-core/old-snapshot-freeze-cpu-02.log`。
- 两份`*-png16-original.glb`由converter原始JSON回归生成：手写RGBA16 PNG，只绑定
  SpecularWeight或SpecularColor，原始档保持PNG字节。512/1024缩图显式拒绝、2048/原始档
  保编码的Node测试见[convert.test.mjs](../../../tools/gltf-prep/convert.test.mjs)。当前正式importer
  应继续给出16-bit precision Unsupported，不允许预处理先静默转RGBA8绕过该边界。

[CPU资格测试](../../rt6_source_fidelity.rs)不请求GPU；真实两ABI回放独立验收。

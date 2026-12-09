# 临时展示几何的规范封装

`estimate_preview_geometry`和`encode_preview_geometry`服务于Host生成的临时舞台或
内置预览几何。该入口没有Project、Catalog、文件路径或GPU依赖；不创建Scene身份。
输出是单节点／单mesh／单primitive的ModelAsset、单块packed bytes及正式解码器取得的
VerifiedPrimitive。Host提供临时ResourceVersion与ModelProjection，并保留相应所有者。

## 输入与格式

默认最多65536顶点／196608索引，单块严格遵守正式`MAX_BLOB_BYTES = 4 MiB`；
Host不能通过更大的参数扩大这个规范上限。名称最多256字节、非空且无控制字符。
保留positions、可选normal／tangent／color和最多四组UV；逐分量输出小端字节。
Skin的joints／weights需要独立skeleton，本入口显式拒绝。

包装不伪造verified proof：先构造当前Model描述及内容BlobId，再调用
`ModelAsset::decode_verified_primitive`验证描述、digest、所有typed用途和实际数组。
失败不返回候选；Source数组与来源文件保持不变。退化面是否可接受沿用正式Model规则。

## 布局与取消

Host必须在调用encode前按estimate申请额度，并保持至输出登记或销毁。
encoded数组精确预留，decoded allowance保守按两倍payload及UV Vec槽计；metadata
包括Model／node／mesh／primitive／block、TypedStream UV槽、BlobSpan和固定短ID／名称。
单块、最多9 streams的校验树、临时引用Vec与fingerprint序列化给出64KiB固定scratch。
它不包含Host的资源／projection容器、Source数组、allocator元数据和stack，不是RSS上限。

编码、bounds扫描每4096个元素检查取消，正式decode前后也检查。正式单primitive解码
当前是同步有界调用，内部没有新的取消callback；不能宣称可在每个decode元素中断。

## 当前证据与接入状态

新增回归覆盖属性逐值往返、四UV、fingerprint／Blob身份、限制／非法索引／NaN／取消，
以及8种StagePreset的全部构件。独立审查修复了8MiB与4MiB单块不一致，并显式列出
Model的UV TypedStream容量。包测试及wasm编译见
[实施证据](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/pathtrace-rt2c-2026-10-05/preview-geometry-results.json)。
该段仅提供纯包装能力；Native光栅／分屏与生产Host预算登记继续接入，没有GUI验收结论。

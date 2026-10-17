# IconRegistry 小图缓存元数据放大量化与修正

## 范围与复现

原基线 `7b376326` 的 icons 源码不包含条目限制；此前 graphics/render/AX 修复已由主代理分别提交。
本次只改 icons 三个文件，不改公开 RegistryLimits、source预算、尺寸上限、pack替换语义或EUI atlas。

任务目录探针 `icon_metadata_probe_before.rs` / `icon_metadata_probe.rs` 只使用公开 `IconRegistry::register_pack`、
`replace_pack`、`prepare_raster`、`stats`；默认规范化与raster预算各16MiB、最多4096个注册icon、最长边512。
不持有返回的 RasterizedIcon Arc，准备后立即drop，不把Arc引用当像素副本。

有效来源为不同纯色的一单位SVG，Original模式。RasterKey由source digest、width/height、color mode组成；
logical size只选择光学源变体，本测试无variants。EUI请求物理width/height是logical rect×DPR向上取整，
不是固定16/20/24/32量化，因此尺寸组合本身也是真实可达的键空间。

计量用自定义GlobalAlloc包装System：记录当前尚未释放的Rust分配请求字节；基线在pack注册后、raster准备前。
它不包含系统allocator的页/块元数据，不是RSS，也不是进程全部内存；固定pack的来源与树内存已从delta中扣除。

## 同输入前后

| 公开调用序列 | before驻留 | after驻留 | before像素payload | after像素payload | before净Rust heap delta | after净Rust heap delta |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 1个icon，131072次合法revision，均准备1×1 | 131072 | 4096 | 524288B | 16384B | 34340872B | 1540104B |
| 固定4096个来源，各准备1×1至1×32，共131072键 | 131072 | 4096 | 8650752B | 524288B | 42205192B | 2031624B |

第一项source估算始终3264B、注册icon始终1个；第二项source估算13369344B、小于默认16MiB，注册数4096。
before像素均未触及16MiB cap，却保留了大量HashMap/LRU/RasterizedIcon/Arc元数据。第一项after驻留由精确payload/4确认；
第二项after对最新4096个key逐一再次公开查询，rasterizations未增加，全部实际命中，配合4096 cap确认驻留。

Debug探针最老键32次访问的总CPU时间为131.627ms→3.726ms；after的第一次访问需要重新光栅化被淘汰键。
这些时间不是Native交互帧耗时，也不是隔离的Release性能基准。两组冷准备总时间本次有增长
（revision 25.60s→39.19s，固定pack 9.75s→18.84s，存在并行构建/探针竞争），不能宣称冷准备加速。
缓存上限的收益是稳定驻留内存及命中扫描成本；较大冷工作集会发生LRU淘汰/重准备，这个权衡被明确保留。

原始结果：`icon-metadata-revision-before.jsonl`、`icon-metadata-revision-after.jsonl`、
`icon-metadata-static-before.jsonl`、`icon-metadata-static-after.jsonl`。

## 最小修正与验证

- `icons/src/registry.rs` 私有固定 `MAX_RASTER_CACHE_ENTRIES=4096`，现有LRU在新结果准备成功后同时满足字节与条目上限。
- 原单项超字节预算/尺寸失败仍发生在任何LRU删除前；无需新增公共限制字段或诊断getter。
- 同key返回同Arc、近期项保留、被淘汰但调用方持有的旧Arc仍有效；不增加pack替换source prune。
- `icons/README.md` 明确像素payload、条目预算、完整Rust heap与RSS的区别。
- 公开API回归构造16来源×16×16小尺寸=4096条目、像素仅1183744B；第4097项需淘汰旧LRU，热key Arc保持，旧返回raster与重建raster像素完全相同并仍有coverage。
- `icon-entry-cap-before.log`：同输入在原实现真实失败（旧LRU Arc仍命中）。
- `cargo test --locked -p cell_icons --features builtin,test-fixtures`：44通过、0失败；包括原byte-budget超限stats/Arc失败原子性、包替换/过期revision、源共享/光学变体/矢量旧帧、LRU等回归。`icon-entry-cap-after.log`。
- scoped rustfmt与diff检查通过；全库Web/文档及Native交互由主代理整合验证。本修复没有Native UI操作。

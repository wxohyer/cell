# V05a 发光强度来源保真

复用已有HDR emissive，raw f64 emissiveFactor × KHR emissiveStrength（default1）只乘一次，无clamp；source snapshot仍保留两个原字段。旧无扩展HDR路径保持。finite/nonnegative、overflow/正underflow、unknown成员/shape/location、unlit与required/library验证均有诊断；不吞transmission/volume，不改schema/shader/限额。

改动仅三tools source＋material_import tests/README与Node convert.mjs/tests/README。Root其它Render/文档改动未碰。CPU tools96pass/1ignored（新增5项），Node9pass（新增3项），fmt/diffcheck通过；真Veach CPU Node输出2发光材质factor/strength精确、透射/空volume保持。

缓存production owner asset_prep.rs真实key与receipt已有converter/lock/package三SHA，新convert脚本会换key；无需改static profile，旧snapshot工具receipt也会被现replay拒。此处只核源码/重算oldnewkeys，不冒称真prepare cold/warm已运行；证明cache-key-source-proof-01.json。

Exact只授扩展语义转换，Veach整体仍Unsupported；Root接caller/fullEditor/wasm及独占GPU验证，未提交。源码SHA/测试日志封存在source-and-tests-proof-01.json。

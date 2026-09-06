# 锁定依赖安全检查

日期：2026-09-06。检查工具 cargo-audit 0.22.2；RustSec 数据库提交
`5a0ebedfe8bdd2e295b171f4162f8c977bcad9a5`，最后更新时间 2026-09-02。
这是该数据库和锁文件的检查结果，不代表对全部依赖源码或未来公告的安全保证。

## 已处置

初次检查发现 h2 0.3.27 对应
[RUSTSEC-2026-0258](https://rustsec.org/advisories/RUSTSEC-2026-0258.html)。
上游说明影响恶意 HTTP/2 对端发送大量空 DATA 帧且接收方不及时排空的场景；
[上游公告](https://github.com/hyperium/hyper/security/advisories/GHSA-q83h-524g-xf6h)
给出的修复版本为 0.4.16。

`cargo tree --workspace --target all -i h2@0.3.27` 定位为
render → gldf-rs → reqwest-wasm → hyper/h2。当前原生与 wasm 单目标树均没有这条
完整可达链，因此没有把锁文件告警写成已复现的产品漏洞。
代码中 GLDF 仅用于未被工作区调用的颜色转换入口；现改为本地 `LightColor` 输入，
移除整个格式/网络依赖。锁文件包数从 571 减为 547，未升级其他第三方版本。

再次执行 `cargo audit --json`：**vulnerabilities.count = 0**。

## 保留并记录的提示

| 提示 | 当前用途与处置 |
| --- | --- |
| cgmath 0.18.0：RUSTSEC-2026-0196，停止维护 | 仅 math 的 dev-dependency，用于独立矩阵/向量对照；不进入生产构建。保留测试 oracle，后续替换需保持对照独立性。 |
| cgmath 0.18.0：RUSTSEC-2026-0197，swap_columns 同索引不健全 | 本仓库没有调用受影响方法，测试只使用向量和 view matrix 对照。未使用忽略列表隐藏该提示。 |
| ttf-parser 0.20.0/0.25.1：RUSTSEC-2026-0192，停止维护 | 字体解析依赖仍在使用，没有把升级至另一个同样停止维护版本当作修复。迁移解析栈需保留字体覆盖、字形几何和 native/Web 回归。当前公告为维护状态提示。 |

## 重跑

```bash
cargo audit --json
cargo tree --locked --workspace --target all -i ttf-parser@0.20.0
cargo tree --locked --workspace --target all -i ttf-parser@0.25.1
```

数据库结果随时间变化；新增漏洞先定位实际依赖路径与功能，再做有针对性的处置。

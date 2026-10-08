# 完整 Material Draft 输入与消费者证据

## 已提交边界

`cf0dd5ec` 提供真实作者根 Anchor，`71d64695` 提供候选 Texture 封闭依赖，
`27495552` 提供已准备材质槽的原子替换。
`b83c3f05` 接入完整前端 Draft 来源、metadata overlay 与材质槽复用。
`beae369e` 提供原会话与缓存的输入冻结、历史 pin 读取和零 IO 派生。
作者修改仍经 Project Command；这些输入与图像不拥有作品正文、Revision 或历史。

`f8879ff2` 完成正式完整材质／Recipe 作者会话接线与未知结果核实，
并修正跨 Session 的迟到 Recipe Applied 不应清掉新项目作者投影的问题。
本提交使用当时既有作者／标量预览；后续完整 Draft Host/UI 的新安装另验。

## 前端独立 GPU

33 项 Material CPU 回归通过，四个 GPU 用例在普通测试中忽略。
feature-off wasm 编译通过。Apple M4／Metal 独立192×192用例一项通过：

| 对比 | 变化像素 |
| --- | ---: |
| 原 Author → 新 Texture Draft | 4,762 |
| Texture Draft → UV／sampler 变化 | 5,457 |
| Blend → Mask | 6,198 |
| 球内单面 → 双面 | 36,864 |
| 原 Author → Cancel | 0，全部字节相同 |

100 次参数更新使 material-only 调用从0增加至100；完整准备、draw 检查、Model验证、
geometry／texture fingerprint 与 decoded-source 查询计数不增加。验证作用域无GPU错误。
首次完整准备中旧display pin引用的问题由实际GPU失败定位，已精确重绑定私有显示引用并补CPU回归。
UV Resolve可复用原封闭纹理key，没有要求每次重新hash像素；原两份失败日志保留。

这些用例每次等待提交完成，不作为连续未完成候选替换压力测试；RGBA8球体图不作为HDR、
BSDF精度或与DropMesh质量比较证据。非默认IOR等当前Raster能力明确Unsupported，保留作者值。

## 原会话输入

新增五项真实 MemoryStorage Project Core 回归在 default 和 memory-authoring-test 下分别通过。
原 Author default四项、memory五项继续通过，测试源码未改。
生产Native库与feature-off wasm编译通过；这里不是Desktop文件重开或窗口验收。

检查覆盖浮动dirty Texture及同Asset两个历史pin的实际像素和来源、各次header请求余量、
factory剩余描述预算、raw／decoded聚合预检、坏旧payload引用修复、读取中实际Root命令变化、
取消／撤权及100次无IO派生。8MiB描述账本不包含全部provider目录克隆或RSS临时布局。
首次从Author零IO复用要求Host先核原Begin Session／cache／whole Author owner；
Domain proof本身不证明创建Session。后续输入以实际弱Session与cache身份拒绝其他handle。

## 原始生成物与未验层

生成物统一位于 `/Volumes/App/codex/Cell-raytrace-qa/rt5/`：

- `material-draft-closure/frontend/`：原始CPU／wasm／GPU日志、冻结SHA、只读审查与九组PNG/raw。
- `material-draft-input/`：五项真实Core回归、原Author回归、预算统计、冻结SHA和只读审查。
- `material-full-host/`：旧完整作者会话的27路径审查、双Session迟到结果回归与Native失败／复验记录。
- `material-author-host/full-ui-after-c.log`：同一组旧App UI七项在新Source API下的兼容检查，11.00秒；不重复累计为十四项。

新完整Draft任务安装、正式窗口输入、保存重开、Web浏览器与高频在途替换仍需各自结果。
配方实窗重开／草稿／用户取消及原白屏限制见
[Recipe证据](../render-recipe-author/README.md)。整套RT5／RT6–RT9不由本记录关闭。

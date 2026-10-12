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

## 正式完整 Draft Host 与实际窗口

`98c41a69`接通原Session上的完整Draft任务、Cold／同引用快速派生、whole Begin输入、
None／失败锁存、迟到排空和当前资格安装。Host新增8项CPU通过（4.33秒），
Root UI9项通过（11.28秒），最终feature-off wasm通过（4.57秒）。
完成读取后的tail Busy状态以真实factory结果作状态注入，再执行真实Apply，验证一次历史与Applied；
这不冒充实际Port尾部Busy。UI latch helper不作为迟到whole Arc竞态的完整流程证明。

Root实际运行独立日志包，二进制SHA
`db358fcdd7cf1f3f4105025395ed0087245bfd703cadab166343c7d2bb8a63d2`，
Native构建14.56秒。通过正式File／ProjectBrowser／Inspector完成：

- 打开真实项目及材质；roughness从0.16到0.65影响实际图像，固定区域变化96,621像素。
- IOR1.7明确报告当前Raster Unsupported，字段保留，清旧图；取消后回原作者图，固定区域差0。
- 正常导入已有cutout GLB，选择生成Texture的精确保存pin；Mask显示真实裁剪图案。
- UV偏移U=0.25改变裁剪位置，固定区域变化35,704像素；双面设置参与实际图像。
- 应用一次完整候选、等待作者来源恢复、保存，正常退出再重开；实际裁剪图与字段保留。
  磁盘正文为Mask0.5、double_sided=true、base_color/sRGB/RGBA，UV offset=[0.25,0]，
  repeat／linear sampler、原精确Texture pin与Command分配的新绑定ID。

一次失焦按统一取消契约清了草稿，没有计为UV成功；重新选择来源、点击数值控件并Return后才完成UV验收。
保存和重开时视口尺寸因首次Material打开的空Hierarchy侧栏不同，未声称二者逐字节相同。
本次没有panic、GPU validation或present错误。

Recipe首次读取出现8次Busy，显式重读又出现5次，随后图像恢复；该问题继续诊断与修复，
不能以材质链路成功关闭Recipe读取竞争。底部旧“应用后更新画面”提示及空Hierarchy已在此窗口发现，
后续独立UI修正与新包复验另记。原始生成物见 `material-draft-host/native/` 的
`source-freeze.json`、`native-proof.json`、九张截图及stdout/stderr日志。

## 后续护读与布局包复验

`0cc0938a`对自有Recipe worker护读，实际worker受控回归1项、原Workbench2项及wasm通过。
`79a58917`根据Project页的实际区域显示浏览器，隐藏未使用层级栏；Project移到Primary的
真实页面回归和Scene恢复通过，表单底部不再假称所有草稿都要Apply后才更新图像。

Root随后运行新独立包SHA
`af680ac402f98d5898f2d3d3dd44d99bcb0d616338845f6e437ffccfe31460e1`，构建18.74秒。
直接打开保存后的Material，实际Mask／UV／双面图像显示，默认空Hierarchy消失、Project面板仍在；
新底部提示在实际控件树和截图中可见。随后首次打开Recipe，未点击“重新读取”便显示HDR材质球。
日志有76次正常present，没有panic／GPU validation／present错误，但仍有3次freeze-result Busy后恢复。
这次成功没有将全部锁竞争或旧白屏归因闭合；其余前景查询继续检查。
原包未覆盖；新证据在 `material-draft-host/native-02/` 的三图、源／二进制指纹、日志与proof。

## 默认模式的空闲运行查询护读

`64b9284b`仅在存在Live Run时读取运行来源，准备服务、回执排空、迟到过滤与Live授权继续执行。
真实CellEditor32帧在Recipe worker读取期间前景Session查询为0（1项，9.45秒），
Live切页／关闭1项、原准备／取消／跨项目5项与wasm8.83秒通过；测试transport helper没有产品入口。

Root运行默认feature-off包SHA
`2536b1b6c020f0e4ead7443c0347ce428d0e47380200b8eddd290b65e0505604`，构建13.25秒。
打开项目时工具最初绑定背后主窗；进程采样在正常NSOpenPanel模态等待，重定位后找到选择窗，
没有据此修改Picker。用户与Root在中间切过Model／Prefab页，因此不把这一轮计为隔离的首次打开测试。
用户明确提供一分钟验收窗后，Root观察真实HDR材质球、执行一次显式重读并再次确认画面，随后正常退出。
日志共有3309次正常present，无panic／validation／present错误；仍有3条Busy后恢复，
其中受控重读阶段1条为authorize_asset_views Busy。暂时竞争的全部归属不由这轮关闭。
生成物在 `runtime-source-admission/native/`：两张实际配方截图、proof、source-freeze、日志与进程采样。

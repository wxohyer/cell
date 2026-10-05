# 蓝图嵌套、引用与编辑区域验收

2026-10-05；实现合同见[实例组合与导航](../architecture/blueprint-instance-navigation.md)。

## 实现

新增正式 `blueprint.create/start/close` Host 操作，复用冻结资源、编译程序、公开 ABI 和
Runtime Owner/Instance 生命周期。Preparing 允许直接父初始化公开属性，Ready 后调用
函数与任务；关闭后序清理子树。资源绑定、接口导入与作品修改统一经 Project Command。
当前基线仍为 v1，没有新增格式转换或旧兼容路径。

真实画布上方新增有界面包屑及“打开所选引用 / 实现”。导航使用完整资源/图身份和
授权读取，保护迟到结果、重复请求、固定历史版本与作者状态。
全屏按钮、视图菜单和 Command/Ctrl+空格汇入同一暂态最大化命令，不写作品或布局快照。
同帧组合键改为保留真实重叠的事件边沿，非重叠按键不会拼成组合键，组合空格不触发试跑。
运行准备回执由背景 Host 服务消费，不依赖可见 UI 帧，不推进模拟时钟。

## 持久测试项目

项目由 Native 菜单创建，资源和图通过正式 prepare/apply/wait/ack 编写并保存；没有直接
写项目 JSON。文件位于 `/Volumes/App/CellProjects`，不包含在源码提交中。

| 项目 | 主入口与用途 | 实际结果 |
| --- | --- | --- |
| `NestedBlueprintLab.cell` | `Root.blueprint` 创建两个 Child，Child 创建 Leaf；Preparing 初值与公开累加 Task | Leaf=25；A=11→14；B=102→104；关闭 A 后 B 仍可调用 |
| `BlueprintReferenceLab.cell` | `Caller.blueprint` 引用 Math 的平方加偏移函数，两处调用 | 偏移0为36/81；仅改Math偏移1为37/82，Caller正文和作者版本不变 |

两项目均保存后重开。最终包 Native 实测 Root→Child→Leaf、返回 Child/Root、
Caller→Math 公开函数实现及返回、全屏按钮和 Command+空格进入/恢复。Root 冷重开后
从界面试跑完成，零故障，作者版本159、dirty=false；引用项目版本74、dirty=false。
最终验收包关闭自动化作者写权限，GUI 保持正常作品编辑权限。

Ctrl+空格的物理输入事件回归通过；本次 macOS CUA 短按未观察到区域切换，不能将它
称为 Native Ctrl+空格通过，也不能据此断言是系统拦截。Windows/Linux 实际设备和 Web
浏览器窗口未在本次验收；共享代码通过 wasm all-targets 编译。

## 自动验证

统一使用 Rust 1.99.0、`--locked --offline` 和实体化 LFS 字体；没有升级依赖。

- 新增回归：子实例6、导航4、最大化4、快速组合键3、背景准备5项均通过。
- `input` 55项、Runtime66项、EUI组合控件277项通过。
- Blueprint62、纯定义14、Editor28、Frontend196项通过（Frontend1项原有忽略）。
- App 综合运行713通过、25忽略、2失败；两失败定位为新增命令遗漏标题菜单及旧预期列表，
  修正后相关Native菜单/调用方18项通过。未用忽略或删测试隐藏失败。
- 背景服务的既有运行调用方20项和Bridge集成9项通过；最大化含burst最终7项通过。
- `cargo check -p cell_editor --all-targets --target wasm32-unknown-unknown` 通过；
  原有Native夹具的wasm错误条件已收窄，Native格式拒绝覆盖保持。
- fmt、check_docs、依赖边界检查与diff检查通过。原有默认feature恢复代码及wasm测试编译
  警告仍有记录，没有将旧警告称为本次新增或伪称全库无警告。

## 原生诊断限制

较早验收窗口在项目切换后出现高CPU与无响应。两次系统sample进程自身SIGBUS，未获得
有效应用堆栈；该窗口已退出。最终包重开完成三层往返与运行，未再次出现，但不能将
快捷键或背景回执修复冒充已证明解决了该次无响应的根因。项目作者字节保持完整。

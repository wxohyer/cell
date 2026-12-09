# 特效 CPU 准备兼容入口

`effect_render_shared`（目录 `frontend/effect_runtime`）向 Scene/资源预览提供统一的特效 CPU 准备接口。
当前 [`src/lib.rs`](src/lib.rs) **仅重导出** `cell_player::scene::effect_render::*`，正式实现已位于 Player，
不是独立的特效运行器，也不再维护第二份资源解码或范围采样算法。

## 职责与边界

- 将调用方已授权的 Effect、Model、Texture 描述与精确版本绑定为渲染资源。
- 复用已准备的纹理数据，并在 CPU 工作集预算内进行必要解码。
- 为显式预览适配提供有界的特效程序范围采样。
- 不查询项目、不授予资源访问能力、不读任意来源路径、不写作者正文。
- 不拥有 Widget、GPU device/queue、窗口、播放会话或 GPU 提交。

调用方负责 ProjectSession 授权、依赖闭包、精确版本与字节访问；GPU 上传和呈现由 renderer/Host 负责。
Scene 的共享运行准备及 Effect 资产预览消费同一份 Player 实现。

## 主要入口与核心数据

本包没有自有的核心 struct；主要是函数兼容入口，不应为文档形式额外引入类型。

| 入口 / 数据类型 | 作用与正式来源 |
| --- | --- |
| `resolve` | 按显式 pin 或授权的当前版本目录解析 `AssetRef`，返回 `ResourceVersion` |
| `build_render_resources` | 从调用方回调和 `PreparedResources` 取得资源，生成 `EffectRenderResources` |
| `program_bounds` | 对默认实例采样程序范围 |
| `program_bounds_instance` | 对指定 `EffectInstance` 采样范围，返回可选 `WorldBounds` |
| `EffectRenderResources` | 渲染所需 CPU 资源集合，定义在 `render::effects`，不是本包自有状态 |

函数实现见 [`player/src/scene/effect_render.rs`](../../player/src/scene/effect_render.rs)。
纹理版本在单次准备内复用；贴图边长上限 2,048、CPU 纹理工作集上限 64 MiB。
体积遮罩要求单级 RGBA8 线性切片图集；错误返回给调用方，不隐式修复资产。

## 依赖关系

[Cargo.toml](Cargo.toml) 直接依赖：

- `cell_player`（`scene`）：正式共享实现与重导出来源。
- `cell_3d`、`db`、`editor_resources`、`render`：当前兼容包保留的领域、身份、资源及渲染依赖。

`asset_preview` 通过本入口准备 Effect 预览；Scene/共享运行从 Player 使用同一实现。
修改 CPU 准备规则应修改 Player 正式实现，不能在这里恢复一套平行算法。

## 验证入口

```bash
cargo test --locked -p effect_render_shared
```

本包只有兼容入口；修改正式实现还需验证 `cell_player` 对应测试及 Scene/Effect 集成。
环境、锁定依赖与跨平台门禁见[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)，
编译和单测不代替实际特效画面验收。

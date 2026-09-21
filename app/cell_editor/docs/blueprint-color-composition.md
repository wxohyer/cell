# Blueprint 缓存与动态绘制的颜色一致性

静止时，节点/连线和不透明网格合成到一个 ExternalImage；按住节点时使用动态几何。
原来普通 Unorm 缓存存着手工 sRGB 编码后的节点像素，外层却按线性输入再次编码，造成发白。

只把缓存换成 sRGB 纹理可以修复不透明底色，但会把缓存的 alpha 混合改成线性空间，
而普通 Unorm 屏幕的动态路径仍在显示编码空间混合。真实像素回归发现阴影和边缘仍不一致。
最终实现保留两条路径一致的目标格式/混合方式，不以调色或放宽阈值掩盖这个差异。

普通非 sRGB 输出下，蓝图不透明中间层显式标记 `SrgbEncodedOpaque`。网格输出与节点
采用相同传递函数；外层按目标的实时标记先解码，再走原线性 tint 与最终输出。
sRGB 附件与所有普通 ExternalImage 保持原来的 `LinearPremultiplied` 契约，硬件采样
已解码的图像不得再次标记。标记只允许 RGBA/BGRA Unorm；透明生产者不得使用此例外。

表示信息属于已注册 GPU 目标，不能从 Unorm 格式猜测，也不缓存进旧顶点：注册/替换后
直接按当前目标选择对应 fragment 入口。普通图片、字体和后续绘制恢复正常入口。
不新增第二张视口纹理、不复制整幅图、不关闭缓存、不改变主题、事务或输入。
不需要 texture view 格式重解释，因此没有引入 WebGL/GLES 不支持的 view_formats 需求。

## 验证

```sh
cargo test --locked -p cell_editor --lib ui::blueprint_pan_visual -- --ignored --nocapture --test-threads=1
cargo test --locked -p render --test external_image_composition
```

RGBA/BGRA，各自 Unorm/UnormSrgb：同样像素容差比较空闲缓存、平移/缩放、按住未移动、
松开和取消拖动，检查画布内外、真实路径切换、GPU validation 与目标数量。
额外验证编码目标与普通目标交错绘制、迟到注册、相同 ID 替换后不重建 mesh、错误标记
被拒绝且原注册仍保留。GPU 原生读回不能代替真实浏览器 WebGPU/WebGL2 的视觉验收。

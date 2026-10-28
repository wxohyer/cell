# ContextMenu 改造记录

本轮起点为 `461f2aa7`，按可靠性、契约统一、视觉与菜单能力三版推进，每版单独提交。
用户要求先编码、测试后补；本记录中的实现结论来自源码与静态复核，不表示编译、测试或
Native/Web 实际验收通过，也不创建或打开蓝图。

## 公共边界

菜单继续使用唯一 OverlayManager 和根 Widget 身份；选择回执使用稳定 MenuItemId，
宿主根据已有业务映射执行操作并管理选择后的关闭，不在基础菜单内执行作品 Command。
常驻导航 Menu 与临时 ContextMenu 各自拥有交互状态，复用已有图标及主题能力。

当前归一 PointerButton 只有 Primary / Secondary；先前审查关于 Middle 直接通过的推断
前提不成立。本轮正式事件处理以实际输入模型为准，不新增不存在的按钮分类。

## 版本一：可靠性

已编码：正式事件入口限定主键，按压后可在菜单面板内拖选，释放确认一次，取消不选择；
Enter／Space 与语义激活保留根菜单 StableId 回执。set_visible 同值调用保持语义身份。

新增 try_add_item、set_items、update_item 和 ContextMenuItemsError，整树最多4096项、
16层、256KiB标签文本，拒绝重复身份；兼容 add_item 可通过 last_items_error 查询拒绝原因。
items_mut 保留粗粒度兼容，下次布局会验证，非法状态不发布可交互菜单。

长菜单按每个面板的可用视口裁剪与滚动，键盘导航让目标行进入可见区，级联面板保留实际
命中而非联合矩形空白命中。上述为待验证的源码合同，未执行构建、测试或界面操作。

## 版本二：契约统一

本版采用明确的打开／重排契约：open_at(position, viewport) 表示新一轮用户打开，
更新会话代际；fit_to_viewport(viewport) 只静默重排，保持可见性与语义身份。
set_items/update_item 按稳定ID协调仍有效的高亮和展开路径。

set_style 验证完整样式，ContextMenuStylePatch 以 StyleOverride 表达字段覆盖及恢复继承；
样式更新同步派生子面板，兼容 style_mut 写入在布局阶段同步，不把子菜单永久留在旧样式。

XML 递归MenuItem消费key、label、disabled和icon-ref，拒绝未知属性/子结构；同一纯参数
解析供作者验证与真实构建使用。事件继续输出 StableId；key_for(id) 提供业务key查询。
菜单没有标准ViewModel值绑定，操作及选择后的关闭仍由Host处理。

ProjectBrowser/Explorer、Hierarchy、Scene创建和蓝图菜单入口迁移到上述定位API。
周期布局不重新打开菜单，业务目标租约和授权判断仍由原Host持有。

## 版本三：视觉与菜单能力

实现目标：分隔线、分组标题、危险项、快捷键、勾选／单选状态，统一列布局、文本裁剪、
圆角阴影，以及延时展开和跨面板指针移动容错。

## 后续验收

按每版的实际差异补有意义的回归：主副键与取消、菜单内拖选、键盘与AX等价、旧身份失效、
动态禁用／排序／删除、深级联与边界翻转、超长列表和文字、图标资源、Theme与显式覆盖、
模态隔离、宿主关闭、XML非法候选原子拒绝及Native/Web实际交互。

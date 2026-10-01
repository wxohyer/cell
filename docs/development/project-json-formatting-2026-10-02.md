# 项目 JSON 保存格式化

日期：2026-10-02。依据：用户要求项目 JSON 文档在存储时格式化，方便人类阅读。
本项接续[蓝图修正实施记录](blueprint-correction-implementation-progress-2026-09-30.md)。

## 正式编码范围

| 数据 | 所有者与入口 |
| --- | --- |
| UI schema 2/3/4/5、字体编辑候选 | UI Adapter、LayoutDocument、composition、font_edit_cache |
| 蓝图 schema 2、定义、程序、蓝图库 | Blueprint Adapter 与领域 codec |
| Scene/Prefab | SceneProjectAdapter、PrefabProjectAdapter |
| Model/Material/Texture/Animation/Effect 与来源记录 | cell_3d 的正式资源、Draft、ImportRecord、SourceMap、ImportReport codec |
| 项目 Manifest、Catalog、Session、磁盘 HEAD | db/Project 的受管发布与正式元数据编码 |

作者正文采用 serde_json 的两空格缩进，保留字段、数组顺序、数值及 UTF-8 文本。
正文沿既有无末尾换行合同，项目元数据沿其文件换行合同。读取同时支持旧紧凑 JSON。
格式化后的实际输出字节继续受原预算约束；不以紧凑大小假装排版后仍在预算内。

正常新建或编辑后经所属 Adapter 编码，再由 Project Command、事务和发布保存。
已经保存且未修改的旧正文可继续保持原字节，普通打开不批量重写，不新增作品修订。
现有作者 schema、epoch、持久 ID 和运行语义保持。

## 摘要与兼容

Catalog/Session 的新对象按新编码产生内容摘要，原历史对象保留。磁盘 HEAD 是可读存储像，
canonical Head 与父链摘要继续使用原编码；提交回执明确记录实际存储像摘要，Watcher
据此确认自身发布，仍拒绝真正外改和 CAS 损坏。

已有中断迁移和格式屏障使用原冻结计划/原像恢复，不用新的缩进字节替换旧计划摘要。
查询 Cursor、身份指纹、协议、日志校验帧和三维数据块沿其既有编码合同。

## 验证状态

正文编码提交：`3e65e392`；元数据与兼容提交：`a9c518e1`，提交说明均为中文。

- Blueprint Editor 全包：134 通过、0 失败。
- UI Editor 全包：126 通过、0 失败。
- Scene Editor 全包：166 通过、0 失败；完整Scene wasm检查通过。
- cell_3d 全包：181 通过、0 失败、1个既有benchmark忽略；wasm检查通过。
- 最新App全包：617通过、0失败、22个既有环境忽略；完整App wasm和Desktop release通过。
- 项目可读JSON专项6通过，包含旧compact连续发布、释放会话后磁盘重开、实际HEAD原像、
  外改/CAS损坏拒绝，以及旧compact中断计划/已安装HEAD的恢复。

Project/db默认完整包：337通过、0失败、1个既有忽略；memory-first专用门禁193通过、0失败，
Project/db wasm检查通过。以上命令最终exit 0；定向回归已包含在相应全包中，不重复累计。
文档、依赖、fmt及环境检查通过，LFS failures为空。原生/UI自动验证、编译和真实浏览器
分开记录；未运行浏览器。

原始日志保存于隔离验收备份的validation-logs目录；失败夹具与最终重跑日志分别保留。
旧夹具中以compact序列化猜测源bytes的断言已改为实际源原像严格比较，未放宽身份/无修改合同。

原生窗口中的最新隔离工程仍保留：已保存修订144有独立只读归档，未确认输入没有被丢弃。
该旧运行会话的租约健康错误需要正常退出重启才能退休；未将源码构建或同路径缓存会话
切换冒充进程重开验收。

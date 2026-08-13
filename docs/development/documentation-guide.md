# 文档维护规则

## 信息归属

- 项目入口：根 `README.md`。
- 视觉探索、页面稿和评审导出：`docs/design/`。
- 已确认的 UI 行为和设计规则：`docs/product/ui/`。
- 跨 crate 架构：`docs/architecture/`。
- 单 crate 设计和使用：crate 的 `README.md` 与 `docs/`。
- API 契约：Rustdoc。
- 设计决策：`docs/adr/`。
- 待办和排期：Issue 或里程碑。
- Codex 的持久执行规则：`AGENTS.md`。

视觉稿不是运行时资源。程序实际加载的共享资源放在 `eui/assets/`，应用专属资源放在
对应的 `app/*/assets/`；设计源文件和评审快照不应从这些目录加载。

## 写作要求

- 文件名使用 kebab-case；目录统一使用 `docs`。
- 开头先说明当前职责和适用范围。
- 清楚区分已实现、限制、提案和历史背景。
- 不在 Markdown 中复制 Cargo 版本、完整 API 清单或容易漂移的测试数量。
- 示例命令应能从文档注明的目录直接运行。
- 优先使用相对链接；移动文件时同步修复所有引用。

## 变更规则

- 公共行为、命令、平台支持或边界变化时，同一变更更新文档。
- 重复出现的说明应选定一个权威页面，其他位置只保留摘要和链接。
- 过时文档要删除或明确标记 Deprecated，不保留两个看似同等有效的版本。
- ADR 记录历史决定；后续变化用新 ADR 取代，不重写旧决策。

## 审查清单

- 链接是否有效？
- 描述是否与源码和 Cargo manifest 一致？
- 是否把规划写成了当前能力？
- 是否产生新的重复来源？
- 目标读者能否在两次导航内找到详细说明？

运行仓库自带检查：

```bash
python3 scripts/check_docs.py
```

它会检查所有 workspace package 是否有 README、本地 Markdown 链接是否存在，以及
是否重新在 `src/` 下散落独立 Markdown 手册。

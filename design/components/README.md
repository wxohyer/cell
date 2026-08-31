# 组件视觉稿

这里保存 EUI 通用组件的视觉稿。每个组件至少覆盖与其能力相符的状态：默认、悬停、
按下、键盘聚焦、禁用、错误和加载。

推荐按组件建目录：

```text
components/
└── button/
    ├── README.md
    ├── button-states-v1.svg
    └── button-density-v1.png
```

组件说明应链接到 [`../../docs/product/ui/design-system.md`](../../docs/product/ui/design-system.md)
以及对应的 `eui/src/widgets/` 实现。只属于某个应用的业务组件应放在该应用的产品视觉
稿目录，不应在这里伪装成通用组件。

## 当前视觉系统

- [EUI 控件视觉系统 v1](eui-widget-system/README.md)（`review`）
- [Cell 小图标系统 v1](cell-icon-system/README.md)（`review`）
- [Cell 控制台 v1](cell-console/README.md)（`draft`）
- [EUI Workbench](eui-workbench/README.md)（`implemented`）
- [Cell Project Explorer](project-explorer/README.md)（`implemented`）

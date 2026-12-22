//! 实际窗口验收通用树形表格。样本只依赖展示数据。
use eui::{
    Align, LinearSlot, TreeGrid, TreeGridColumn, TreeGridRow, TreeGridRowId, UiFrame, UiRuntime,
    UiScene, VBox,
};
use eui_winit::{EuiApplication, FrameOutput, WindowSpec, run_app};
use math::Vec2;

struct TreeGridExample {
    runtime: UiRuntime,
}

impl EuiApplication for TreeGridExample {
    fn init() -> Self {
        let mut grid = TreeGrid::new(vec![
            TreeGridColumn::new("名称", 300.0),
            TreeGridColumn::new("当前值", 220.0),
            TreeGridColumn::new("类型", 200.0),
        ]);
        let locals = TreeGridRowId::from_u128(1);
        let points = TreeGridRowId::from_u128(3);
        let instances = TreeGridRowId::from_u128(6);
        let mut rows = vec![
            TreeGridRow::new(locals, ["局部变量"]).with_expanded(true),
            TreeGridRow::new(TreeGridRowId::from_u128(2), ["DeltaTime", "0.016", "Float"])
                .with_parent(locals),
            TreeGridRow::new(points, ["Position", "2 个字段", "Vector2"]).with_parent(locals),
            TreeGridRow::new(TreeGridRowId::from_u128(4), ["x", "12", "Float"]).with_parent(points),
            TreeGridRow::new(TreeGridRowId::from_u128(5), ["y", "4", "Float"]).with_parent(points),
            TreeGridRow::new(instances, ["实例变量 · 100,000 项"]).with_expanded(true),
        ];
        rows.extend((0..100_000).map(|index| {
            TreeGridRow::new(
                TreeGridRowId::from_u128(7 + index),
                [format!("Value_{index:05}"), index.to_string(), "Int".into()],
            )
            .with_parent(instances)
        }));
        grid.set_rows(rows).expect("valid example rows");

        let mut root = VBox::new();
        root.add_child_with_slot(
            Box::new(grid),
            LinearSlot {
                grow: 1.0,
                cross_align: Align::Stretch,
                ..Default::default()
            },
        )
        .expect("valid grid slot");
        Self {
            runtime: UiRuntime::new(UiScene::new(root)),
        }
    }

    fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    fn process_frame(&mut self, frame: UiFrame, _: Vec2) -> FrameOutput {
        for action in frame.actions {
            println!("{:?} {:?}", action.kind, action.value);
        }
        FrameOutput::with_overlay(frame.mesh, frame.overlay_mesh, frame.mesh_changed)
    }
}

fn main() -> anyhow::Result<()> {
    run_app::<TreeGridExample>(
        WindowSpec::new("EUI TreeGrid", (760, 560))
            .with_app_name("EUI TreeGrid")
            .with_min_size(460, 300),
    )
}

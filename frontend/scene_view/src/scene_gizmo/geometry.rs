//! 场景变换手柄的几何构建、命中测试、屏幕网格生成与相对绘制变换求解。

use super::*;

impl Geometry {
    pub(crate) fn new(
        snapshot: &SceneResourceSnapshot,
        entity: SceneEntityId,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Self, String> {
        let selected = snapshot.scene.entities.get(&entity).ok_or("实体不存在")?;
        // 正式 Scene 查询接受作者实体与 Prefab 放置根；
        // 展开的 Prefab 节点使用 ProjectedEntityId::Prefab，不进入此作者 ID 入口。
        let original = *snapshot.scene.transform(entity).ok_or("实体缺少变换")?;
        let parent = ancestor_world(&snapshot.scene, selected.parent)?;
        Self::from_pose(Some(entity), original, parent, camera, size)
    }

    pub(super) fn from_pose(
        entity: Option<SceneEntityId>,
        original: SceneTransform,
        parent: Affine3d,
        camera: StaticCamera,
        size: Vec2,
    ) -> Result<Self, String> {
        original.validate().map_err(|e| e.to_string())?;
        let inverse_parent = inverse_linear(parent).ok_or("父变换不可逆或接近奇异")?;
        let rotation =
            Affine3d::from_scale_rotation_translation([1.; 3], original.rotation, [0.; 3]);
        let basis = (parent * rotation).columns();
        let mut axes = [[0.; 3]; 3];
        for i in 0..3 {
            axes[i] = normalize(basis[i]).ok_or("局部轴不是有效方向")?;
        }
        let projection = Projection::new(camera, size)?;
        let pivot = sub(parent.transform_point(original.translation), camera.origin);
        // 手柄的绘制和命中仍使用真实枢轴，键盘变换不要求它位于视锥内。
        let (pixel, depth) = projection.project(pivot).unwrap_or((size * 0.5, 0.5));
        let reference = projection.unproject(pixel, depth)?;
        let step = projection.unproject(Vec2::new(pixel.x, pixel.y + AXIS_PIXELS as f32), depth)?;
        let length = norm(sub(step, reference));
        if !length.is_finite() || length <= 1e-12 {
            return Err("视口尺度不可解".into());
        }
        let local_basis = [basis[0], basis[1], basis[2]];
        Ok(Self {
            entity,
            original,
            parent,
            inverse_parent,
            projection,
            pivot,
            axes,
            local_axes: axes,
            length,
            tool: Tool::Move,
            space: Space::Local,
            basis: local_basis,
            local_basis,
            forward: camera.forward,
            relative_draws: Arc::new(OnceLock::new()),
        })
    }

    pub(crate) fn with_tool(mut self, tool: Tool) -> Self {
        self.tool = tool;
        self
    }

    pub(crate) fn with_space(mut self, space: Space) -> Self {
        self.space = space;
        self.apply_space();
        self
    }

    /// 将 Gizmo 枢轴重定位到指定世界点（用于多选中位点枢轴），并按新深度重算 90px 尺度。
    pub(crate) fn with_pivot_world(mut self, pivot_world: V3, camera: StaticCamera) -> Self {
        let pivot = sub(pivot_world, camera.origin);
        if finite(pivot) {
            self.pivot = pivot;
            if let Some((pixel, depth)) = self.projection.project(pivot)
                && let Ok(step) = self
                    .projection
                    .unproject(Vec2::new(pixel.x, pixel.y + AXIS_PIXELS as f32), depth)
            {
                let length = norm(sub(step, pivot));
                if length.is_finite() && length > 1e-12 {
                    self.length = length;
                }
            }
        }
        self
    }

    fn apply_space(&mut self) {
        match self.space {
            Space::Local => {
                self.axes = self.local_axes;
                self.basis = self.local_basis;
            }
            Space::World => {
                self.axes = WORLD_AXES;
                self.basis = WORLD_AXES;
            }
        }
    }

    /// 局部参数手柄使用的完整作者仿射基底，包含带符号缩放。
    pub(crate) fn author_world(&self) -> Affine3d {
        self.parent
            * Affine3d::from_scale_rotation_translation(
                self.original.scale,
                self.original.rotation,
                self.original.translation,
            )
    }

    /// 呈现几何跟随草稿；求解器保留冻结作者基底。
    pub(crate) fn with_transform(&self, transform: SceneTransform) -> Result<Self, String> {
        transform.validate().map_err(|e| e.to_string())?;
        let delta = self.translation_delta(transform)?;
        let mut result = self.clone();
        result.pivot = add(self.pivot, delta);
        let rotation =
            Affine3d::from_scale_rotation_translation([1.; 3], transform.rotation, [0.; 3]);
        let basis = (self.parent * rotation).columns();
        for (axis, vector) in basis[..3].iter().enumerate() {
            result.local_basis[axis] = *vector;
            result.local_axes[axis] = normalize(*vector).ok_or("草稿局部轴不可解")?;
        }
        result.apply_space();
        if let Some((pixel, depth)) = self.projection.project(result.pivot) {
            let step = self
                .projection
                .unproject(Vec2::new(pixel.x, pixel.y + AXIS_PIXELS as f32), depth)?;
            let length = norm(sub(step, result.pivot));
            if length.is_finite() && length > 1e-12 {
                result.length = length;
            }
        }
        Ok(result)
    }

    /// 命中优先级稳定：统一缩放中心、缩放端点、移动面、移动轴、旋转环。
    /// 通用模式的缩放轴仅供显示，不抢占移动轴命中区域。
    pub(crate) fn hit(&self, point: Vec2) -> Option<Handle> {
        if !finite_pixel(point) {
            return None;
        }
        let start = self.projection.project(self.pivot)?.0;
        if matches!(self.tool, Tool::Scale | Tool::Universal) {
            if (point.x - start.x).abs() <= 8. && (point.y - start.y).abs() <= 8. {
                return Some(Handle::ScaleUniform);
            }
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                let Some(end) = self.scale_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 14. {
                    continue;
                }
                let d = if self.tool == Tool::Scale {
                    segment_distance(point, start, end)
                } else {
                    pixel_distance(point, end)
                };
                if d < distance {
                    nearest = Some(Handle::ScaleAxis(axis));
                    distance = d;
                }
            }
            if nearest.is_some() {
                return nearest;
            }
        }
        if matches!(self.tool, Tool::Move | Tool::Universal) {
            for (a, b) in PLANES {
                if let Some(p) = self.plane_pixels(a, b)
                    && (inside_triangle(point, p[0], p[1], p[2])
                        || inside_triangle(point, p[0], p[2], p[3]))
                {
                    return Some(Handle::Plane(a, b));
                }
            }
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                let Some(end) = self.axis_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 12. {
                    continue;
                }
                let d = segment_distance(point, start, end);
                if d < distance {
                    distance = d;
                    nearest = Some(Handle::Axis(axis));
                }
            }
            if nearest.is_some() {
                return nearest;
            }
        }
        if matches!(self.tool, Tool::Rotate | Tool::Universal) {
            let mut nearest = None;
            let mut distance = HIT_PIXELS;
            for axis in 0..3 {
                for segment in self.ring_segments(axis) {
                    let d = segment_distance(point, segment.0, segment.1);
                    if d < distance {
                        distance = d;
                        nearest = Some(Handle::RotateAxis(axis));
                    }
                }
            }
            return nearest;
        }
        None
    }

    pub(crate) fn begin(&self, handle: Handle, point: Vec2) -> Result<TransformDrag, String> {
        if !self.allows(handle) {
            return Err("当前工具不支持该手柄".into());
        }
        let ray = self.projection.ray(point)?;
        let operation = match handle {
            Handle::Axis(axis) => {
                let constraint = Constraint::Axis(self.axes[axis]);
                let start = constraint.solve(ray, self.pivot)?;
                DragOperation::Translate {
                    constraint,
                    start,
                    space: self.space,
                }
            }
            Handle::Plane(a, b) => {
                let constraint = Constraint::Plane(
                    normalize(cross(self.axes[a], self.axes[b])).ok_or("局部平面接近退化")?,
                );
                let start = constraint.solve(ray, self.pivot)?;
                DragOperation::Translate {
                    constraint,
                    start,
                    space: self.space,
                }
            }
            Handle::RotateAxis(axis) => {
                let (a, b) = ring_axes(axis);
                let normal =
                    normalize(cross(self.basis[a], self.basis[b])).ok_or("旋转平面接近退化")?;
                let (author_inverse, world_parent_axis) = match self.space {
                    Space::Local => {
                        let inverse_rotation = rotation_inverse(self.original.rotation)?;
                        (inverse_rotation * self.inverse_parent, None)
                    }
                    Space::World => {
                        let parent_axis =
                            normalize(self.inverse_parent.transform_vector(WORLD_AXES[axis]))
                                .ok_or("世界旋转轴在父空间中退化")?;
                        (Affine3d::IDENTITY, Some(parent_axis))
                    }
                };
                // 绘制、拾取和角度求解共用同一变换后的平面。
                let minimum_radius = self.ring_radius(axis) * 0.04;
                let initial = rotation_angle(
                    ray,
                    self.pivot,
                    normal,
                    author_inverse,
                    axis,
                    minimum_radius,
                )?;
                DragOperation::Rotate {
                    axis,
                    normal,
                    author_inverse,
                    world_parent_axis,
                    initial,
                    previous: initial,
                    accumulated: 0.,
                    minimum_radius,
                }
            }
            Handle::ScaleAxis(axis) => {
                // 缩放始终沿实体局部轴求解，避免在非剪切 TRS 模型中引入剪切歧义。
                let direction = self.local_axes[axis];
                let start = dot(
                    Constraint::Axis(direction).solve(ray, self.pivot)?,
                    direction,
                );
                DragOperation::ScaleAxis {
                    axis,
                    direction,
                    start,
                    length: self.length,
                }
            }
            Handle::ScaleUniform => DragOperation::ScaleUniform { start: point },
        };
        let initial_world_rot_axis = match handle {
            Handle::RotateAxis(axis) => self.axes[axis],
            _ => [0., 0., 1.],
        };
        Ok(TransformDrag {
            projection: self.projection.clone(),
            pivot: self.pivot,
            original: self.original,
            inverse_parent: self.inverse_parent,
            operation,
            handle,
            value: self.original,
            local_translation_delta: [0.; 3],
            last_world_translation_delta: [0.; 3],
            accumulated_degrees: 0.,
            last_rotation_rad: 0.,
            last_rotation_world_axis: initial_world_rot_axis,
            scale_factor: 1.,
        })
    }

    fn allows(&self, handle: Handle) -> bool {
        match handle {
            Handle::Axis(a) => a < 3 && matches!(self.tool, Tool::Move | Tool::Universal),
            Handle::Plane(a, b) => {
                a < b && b < 3 && matches!(self.tool, Tool::Move | Tool::Universal)
            }
            Handle::RotateAxis(a) => a < 3 && matches!(self.tool, Tool::Rotate | Tool::Universal),
            Handle::ScaleAxis(a) => a < 3 && matches!(self.tool, Tool::Scale | Tool::Universal),
            Handle::ScaleUniform => matches!(self.tool, Tool::Scale | Tool::Universal),
        }
    }

    /// 纯平移保留已接受矩阵的增量路径；旋转/缩放组合缓存的作者相对实体与模型节点变换，
    /// 避免巨大绝对原点丢失微小模型偏移并在缩放时放大误差，不重新加载资源。
    pub(crate) fn overrides(
        &self,
        snapshot: &SceneResourceSnapshot,
        transform: SceneTransform,
    ) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
        let entity = self.entity.ok_or("没有场景实体可预览")?;
        let delta = self.translation_delta(transform)?;
        let changes_linear =
            transform.rotation != self.original.rotation || transform.scale != self.original.scale;
        let relative_draws = if changes_linear {
            let ratios = std::array::from_fn(|i| transform.scale[i] / self.original.scale[i]);
            if !finite(ratios) {
                return Err("缩放比率超出有限范围".into());
            }
            Some(
                self.relative_draws
                    .get_or_init(|| author_relative_draws(snapshot, entity))
                    .as_ref()
                    .map_err(|e| e.clone())?,
            )
        } else {
            None
        };
        let selected_world = self.parent
            * Affine3d::from_scale_rotation_translation(
                transform.scale,
                transform.rotation,
                transform.translation,
            );
        let selected = ProjectedEntityId::Author(entity);
        let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
        for entity in &snapshot.projection.entities {
            if let Some(parent) = entity.parent {
                children.entry(parent).or_default().push(entity.id);
            }
        }
        let mut descendants = BTreeSet::new();
        let mut pending = vec![selected];
        while let Some(id) = pending.pop() {
            if descendants.insert(id)
                && let Some(children) = children.get(&id)
            {
                pending.extend(children.iter().copied());
            }
        }
        let mut result = BTreeMap::new();
        for draw in &snapshot.projection.draws {
            if descendants.contains(&draw.entity) {
                let mut columns = draw.world.columns();
                if let Some(relative) = relative_draws {
                    columns = (selected_world
                        * *relative.get(&draw.id).ok_or("预览 draw 缺少作者相对变换")?)
                    .columns();
                } else if delta != [0.; 3] {
                    columns[3] = add(columns[3], delta);
                }
                let world = Affine3d::from_columns(columns);
                if !world.is_finite() {
                    return Err("临时预览变换超出有限范围".into());
                }
                result.insert(draw.id.clone(), world);
            }
        }
        Ok(result)
    }

    pub(crate) fn mesh(
        &self,
        hover: Option<Handle>,
        active: Option<Handle>,
        colors: &GuideColors,
    ) -> GizmoMesh {
        let mut mesh = GizmoMesh::default();
        let Some((start, _)) = self.projection.project(self.pivot) else {
            return mesh;
        };
        if matches!(self.tool, Tool::Rotate | Tool::Universal) {
            for axis in 0..3 {
                let handle = Handle::RotateAxis(axis);
                for (a, b, back) in self.ring_segments(axis) {
                    let color = handle_color(
                        colors,
                        axis,
                        handle,
                        hover,
                        active,
                        if back { 0.36 } else { 1. },
                    );
                    outlined_line(colors, &mut mesh, a, b, 1.8, color);
                }
                if (hover == Some(handle) || active == Some(handle))
                    && let Some((point, _)) = self
                        .projection
                        .project(self.ring_point(axis, std::f64::consts::FRAC_PI_4))
                {
                    axis_label(
                        colors,
                        &mut mesh,
                        axis,
                        point + Vec2::new(7., -12.),
                        handle_color(colors, axis, handle, hover, active, 1.),
                    );
                }
            }
        }
        if matches!(self.tool, Tool::Move | Tool::Universal) {
            for (a, b) in PLANES {
                if let Some(p) = self.plane_pixels(a, b) {
                    let handle = Handle::Plane(a, b);
                    let color = handle_color(colors, 3 - a - b, handle, hover, active, 0.32);
                    triangle(&mut mesh, [p[0], p[1], p[2]], color);
                    triangle(&mut mesh, [p[0], p[2], p[3]], color);
                    let border = handle_color(colors, 3 - a - b, handle, hover, active, 0.8);
                    for i in 0..4 {
                        outlined_line(colors, &mut mesh, p[i], p[(i + 1) % 4], 1.2, border);
                    }
                }
            }
            for axis in 0..3 {
                let Some(end) = self.axis_pixel(axis) else {
                    continue;
                };
                let len = pixel_distance(start, end);
                if len < 12. {
                    continue;
                }
                let direction = [
                    (end.x - start.x) as f64 / len,
                    (end.y - start.y) as f64 / len,
                ];
                let base = Vec2::new(
                    end.x - (direction[0] * 10.) as f32,
                    end.y - (direction[1] * 10.) as f32,
                );
                let left = Vec2::new(
                    base.x - (direction[1] * 4.5) as f32,
                    base.y + (direction[0] * 4.5) as f32,
                );
                let right = Vec2::new(
                    base.x + (direction[1] * 4.5) as f32,
                    base.y - (direction[0] * 4.5) as f32,
                );
                let color = handle_color(colors, axis, Handle::Axis(axis), hover, active, 1.);
                outlined_line(colors, &mut mesh, start, base, 2., color);
                for (a, b) in [(end, left), (left, right), (right, end)] {
                    line(
                        &mut mesh,
                        a,
                        b,
                        2.,
                        colors.outline.map(|v| v * color[3] * 0.7),
                    );
                }
                triangle(&mut mesh, [end, left, right], color);
                if hover == Some(Handle::Axis(axis)) || active == Some(Handle::Axis(axis)) {
                    axis_label(colors, &mut mesh, axis, end + Vec2::new(8., -12.), color);
                }
            }
            for (a, b) in PLANES {
                let handle = Handle::Plane(a, b);
                if (hover == Some(handle) || active == Some(handle))
                    && let Some(p) = self.plane_pixels(a, b)
                {
                    let center = (p[0] + p[2]) * 0.5 + Vec2::new(-6., -14.);
                    let color = handle_color(colors, 3 - a - b, handle, hover, active, 1.);
                    axis_label(colors, &mut mesh, a, center, color);
                    axis_label(colors, &mut mesh, b, center + Vec2::new(8., 0.), color);
                }
            }
        }
        if matches!(self.tool, Tool::Scale | Tool::Universal) {
            for axis in 0..3 {
                let Some(end) = self.scale_pixel(axis) else {
                    continue;
                };
                if pixel_distance(start, end) < 14. {
                    continue;
                }
                let handle = Handle::ScaleAxis(axis);
                let color = handle_color(colors, axis, handle, hover, active, 1.);
                if self.tool == Tool::Scale {
                    outlined_line(colors, &mut mesh, start, end, 2., color);
                }
                square(colors, &mut mesh, end, 5., color);
                if hover == Some(handle) || active == Some(handle) {
                    axis_label(colors, &mut mesh, axis, end + Vec2::new(8., 5.), color);
                }
            }
            let opacity = if active.is_some() && active != Some(Handle::ScaleUniform) {
                0.32
            } else {
                1.
            };
            let color =
                if active == Some(Handle::ScaleUniform) || hover == Some(Handle::ScaleUniform) {
                    colors.hover
                } else {
                    colors.wire
                }
                .map(|v| v * opacity);
            square(colors, &mut mesh, start, 5.5, color);
            if hover == Some(Handle::ScaleUniform) || active == Some(Handle::ScaleUniform) {
                for axis in 0..3 {
                    axis_label(
                        colors,
                        &mut mesh,
                        axis,
                        start + Vec2::new(10. + axis as f32 * 8., 9.),
                        color,
                    );
                }
            }
        }
        mesh
    }

    fn translation_delta(&self, transform: SceneTransform) -> Result<V3, String> {
        transform.validate().map_err(|e| e.to_string())?;
        let delta = self
            .parent
            .transform_vector(sub(transform.translation, self.original.translation));
        if !finite(delta) {
            return Err("平移增量超出有限范围".into());
        }
        Ok(delta)
    }
    pub(super) fn axis_pixel(&self, axis: usize) -> Option<Vec2> {
        self.projection
            .project(add(self.pivot, mul(self.axes[axis], self.length)))
            .map(|v| v.0)
    }
    pub(super) fn scale_pixel(&self, axis: usize) -> Option<Vec2> {
        let factor = if self.tool == Tool::Universal {
            0.54
        } else {
            1.
        };
        self.projection
            .project(add(
                self.pivot,
                mul(self.local_axes[axis], self.length * factor),
            ))
            .map(|v| v.0)
    }
    pub(super) fn ring_point(&self, axis: usize, angle: f64) -> V3 {
        let (a, b) = ring_axes(axis);
        let factor = self.ring_radius(axis);
        add(
            self.pivot,
            mul(
                add(
                    mul(self.basis[a], angle.cos()),
                    mul(self.basis[b], angle.sin()),
                ),
                factor,
            ),
        )
    }
    fn ring_radius(&self, axis: usize) -> f64 {
        let (a, b) = ring_axes(axis);
        let radius = self.length
            * if self.tool == Tool::Universal {
                0.73
            } else {
                1.
            };
        // 仿射圆最长半径是两个基向量的最大奇异值；
        // 带缩放的 2×2 Gram 计算使剪切父级下的显示半径也接近 90px。
        let scale = norm(self.basis[a]).max(norm(self.basis[b]));
        let va = mul(self.basis[a], 1. / scale);
        let vb = mul(self.basis[b], 1. / scale);
        let aa = dot(va, va);
        let bb = dot(vb, vb);
        let ab = dot(va, vb);
        let maximum = ((aa + bb + (aa - bb).hypot(2. * ab)) * 0.5).sqrt();
        radius / scale / maximum
    }
    fn ring_segments(&self, axis: usize) -> Vec<(Vec2, Vec2, bool)> {
        let mut result = Vec::with_capacity(RING_SEGMENTS);
        for i in 0..RING_SEGMENTS {
            let a = std::f64::consts::TAU * i as f64 / RING_SEGMENTS as f64;
            let b = std::f64::consts::TAU * (i + 1) as f64 / RING_SEGMENTS as f64;
            if let (Some((p, _)), Some((q, _))) = (
                self.projection.project(self.ring_point(axis, a)),
                self.projection.project(self.ring_point(axis, b)),
            ) {
                let back = dot(
                    sub(self.ring_point(axis, (a + b) * 0.5), self.pivot),
                    self.forward,
                ) > 0.;
                result.push((p, q, back));
            }
        }
        result
    }
    pub(super) fn plane_pixels(&self, a: usize, b: usize) -> Option<[Vec2; 4]> {
        // Free-standing poses currently expose the three axis handles only.
        self.entity?;
        let mut result = [Vec2::ZERO; 4];
        for (i, (u, v)) in [(0.22, 0.22), (0.40, 0.22), (0.40, 0.40), (0.22, 0.40)]
            .into_iter()
            .enumerate()
        {
            let p = add(
                self.pivot,
                add(
                    mul(self.axes[a], self.length * u),
                    mul(self.axes[b], self.length * v),
                ),
            );
            result[i] = self.projection.project(p)?.0;
        }
        // 投影边不能成为不可见的宽命中区域。
        if triangle_area(result[0], result[1], result[2]).abs() < 8. {
            return None;
        }
        Some(result)
    }
}

/// 只为已接受投影中存在的绘制派生变换，不扩展新绘制或解释材质/可见性规则。
/// 局部值来自冻结作者文档，不能从绝对世界矩阵求逆找回这些微小偏移。
/// 当前投影拒绝 Prefab 变换覆盖和嵌套定义；材质绑定不改变此变换链。
fn author_relative_draws(
    snapshot: &SceneResourceSnapshot,
    selected: SceneEntityId,
) -> Result<BTreeMap<DrawIdentity, Affine3d>, String> {
    let selected = ProjectedEntityId::Author(selected);
    let entities: BTreeMap<_, _> = snapshot
        .projection
        .entities
        .iter()
        .map(|e| (e.id, e))
        .collect();
    let mut children: BTreeMap<ProjectedEntityId, Vec<ProjectedEntityId>> = BTreeMap::new();
    for entity in &snapshot.projection.entities {
        if let Some(parent) = entity.parent {
            children.entry(parent).or_default().push(entity.id);
        }
    }
    let mut descendants = BTreeSet::new();
    let mut pending = vec![selected];
    while let Some(id) = pending.pop() {
        if descendants.insert(id)
            && let Some(children) = children.get(&id)
        {
            pending.extend(children.iter().copied());
        }
    }
    let instances: BTreeMap<_, _> = snapshot
        .scene
        .components
        .values()
        .filter_map(|component| {
            if let SceneComponentKind::PrefabInstance {
                instance, prefab, ..
            } = component.kind
            {
                Some((instance, prefab))
            } else {
                None
            }
        })
        .collect();
    let local_transform = |id| -> Result<SceneTransform, String> {
        let transform = match id {
            ProjectedEntityId::Author(id) => snapshot.scene.transform(id),
            ProjectedEntityId::Prefab { instance, entity } => instances
                .get(&instance)
                .and_then(|asset| snapshot.resources.prefabs.get(asset))
                .and_then(|prefab| prefab.document.scene.transform(entity)),
        };
        transform
            .copied()
            .ok_or_else(|| "预览实体缺少冻结的作者变换".into())
    };
    let mut relative_entities = BTreeMap::from([(selected, Affine3d::IDENTITY)]);
    let mut models = BTreeMap::new();
    let mut result = BTreeMap::new();
    for draw in &snapshot.projection.draws {
        if !descendants.contains(&draw.entity) {
            continue;
        }
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = draw.entity;
        while !relative_entities.contains_key(&current) {
            if !seen.insert(current) {
                return Err("预览层次包含循环".into());
            }
            chain.push((current, local_transform(current)?));
            current = entities
                .get(&current)
                .and_then(|e| e.parent)
                .ok_or("预览子树缺少父级")?;
        }
        let mut relative = relative_entities[&current];
        for (id, transform) in chain.into_iter().rev() {
            relative = relative
                * Affine3d::from_scale_rotation_translation(
                    transform.scale,
                    transform.rotation,
                    transform.translation,
                );
            relative_entities.insert(id, relative);
        }
        let model_local = if let Some(key) = draw.geometry.model() {
            if let std::collections::btree_map::Entry::Vacant(entry) = models.entry(key.model) {
                let model = snapshot
                    .resources
                    .models
                    .get(&key.model.asset)
                    .filter(|model| model.version == key.model)
                    .ok_or("预览 draw 缺少冻结的 Model")?;
                entry.insert(model_node_transforms(&model.document)?);
            }
            *models[&key.model]
                .get(&draw.id.node)
                .ok_or("预览 draw 缺少 Model 节点")?
        } else {
            Affine3d::IDENTITY
        };
        let relative = relative_entities[&draw.entity] * model_local;
        if !relative.is_finite() {
            return Err("预览作者相对变换超出有限范围".into());
        }
        result.insert(draw.id.clone(), relative);
    }
    Ok(result)
}

fn model_node_transforms(
    model: &cell_3d::asset::ModelAsset,
) -> Result<BTreeMap<cell_3d::asset::LocalId, Affine3d>, String> {
    let nodes: BTreeMap<_, _> = model.nodes.iter().map(|n| (&n.id, n)).collect();
    let mut transforms = BTreeMap::new();
    for node in &model.nodes {
        let mut chain = Vec::new();
        let mut seen = BTreeSet::new();
        let mut current = Some(&node.id);
        while let Some(id) = current {
            if transforms.contains_key(id) {
                break;
            }
            if !seen.insert(id) {
                return Err("Model 节点包含循环".into());
            }
            let node = nodes.get(id).ok_or("Model 节点缺少父级")?;
            chain.push(*node);
            current = node.parent.as_ref();
        }
        let mut parent = current
            .map(|id| transforms[id])
            .unwrap_or(Affine3d::IDENTITY);
        for node in chain.into_iter().rev() {
            let t = node.transform;
            parent = parent
                * Affine3d::from_scale_rotation_translation(t.scale, t.rotation, t.translation);
            if !parent.is_finite() {
                return Err("Model 相对变换超出有限范围".into());
            }
            transforms.insert(node.id.clone(), parent);
        }
    }
    Ok(transforms)
}

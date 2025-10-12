pub trait Curve<P> {
    fn point_at(&self, t: f32) -> P;
    fn tangent_at(&self, t: f32) -> P;
    fn length(&self, steps: usize) -> f32 {
        // 简单数值积分
        let mut len = 0.0;
        let mut prev = self.point_at(0.0);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let p = self.point_at(t);
            len += prev.distance(p);
            prev = p;
        }
        len
    }
}

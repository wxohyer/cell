/// 热量超过阈值时，燃料转化为火焰寿命。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FuelSettings {
    pub enabled: bool,
    pub ignition_heat: f32,
    /// 一阶燃料消耗速率，单位为每秒。
    pub burn_rate: f32,
}

impl Default for FuelSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            ignition_heat: 0.5,
            burn_rate: 4.0,
        }
    }
}

use cell_blueprint_function::{
    BlueprintSnapshot, ScalarConstraints, blueprint_object, export_object_guest,
    node_v2::NodeBusinessError, object::ObjectEvents,
};

#[derive(BlueprintSnapshot)]
pub struct Engine {
    #[snapshot(constraints=ScalarConstraints::Number{min:Some(0.0),max:Some(720.0_f64.next_down())})]
    angle: f64,
    #[snapshot(constraints=ScalarConstraints::Integer{min:Some(0),max:None})]
    cycles: i64,
}

#[blueprint_object(
    library = "org.example.fourstroke",
    namespace = "9bfd35be-f288-4be4-8ab9-b4a61a80fc37",
    version = "1.0.0",
    key = "engine",
    constructor = "create"
)]
impl Engine {
    #[method(id = "advance", emits = "cycle_completed", error = "invalid_step")]
    fn advance(&mut self, delta: f64, events: &mut ObjectEvents) -> Result<(), NodeBusinessError> {
        let error = || NodeBusinessError::new("invalid_step", "range");
        if !(0.0..=720.0).contains(&delta) {
            return Err(error());
        }
        self.angle += delta;
        if self.angle >= 720.0 {
            self.angle -= 720.0;
            self.cycles = self.cycles.checked_add(1).ok_or_else(error)?;
            events.emit("cycle_completed");
        }
        Ok(())
    }

    #[method(id = "read_angle")]
    fn angle(&self) -> f64 {
        self.angle
    }

    pub fn internal(&self) -> i64 {
        self.cycles
    }
}
export_object_guest!(Engine);

#[cfg(all(not(test), not(target_arch = "wasm32")))]
fn main() {
    use cell_blueprint_function::object::BlueprintObject;
    println!(
        "{}",
        serde_json::to_string_pretty(&Engine::api().unwrap()).unwrap()
    );
}

use std::cell::Cell;
use std::rc::Rc;

use db::ProjectId;
use wasm_bindgen::JsCast;
use wasm_bindgen::closure::Closure;
use web_sys::{BroadcastChannel, MessageEvent};

use crate::ProjectRevision;

pub struct WebProjectGenerationChannel {
    channel: BroadcastChannel,
    observed_generation: Rc<Cell<u64>>,
    _listener: Closure<dyn FnMut(MessageEvent)>,
}

impl WebProjectGenerationChannel {
    pub fn open(project: ProjectId) -> Result<Self, wasm_bindgen::JsValue> {
        let channel =
            BroadcastChannel::new(&format!("cell-baseline-1-project-generation:{project}"))?;
        let observed_generation = Rc::new(Cell::new(0));
        let observed = observed_generation.clone();
        let listener = Closure::<dyn FnMut(MessageEvent)>::new(move |event: MessageEvent| {
            if let Some(value) = event.data().as_string()
                && let Ok(generation) = value.parse::<u64>()
            {
                observed.set(observed.get().max(generation));
            }
        });
        channel.set_onmessage(Some(listener.as_ref().unchecked_ref()));
        Ok(Self {
            channel,
            observed_generation,
            _listener: listener,
        })
    }

    #[cfg(test)]
    pub(crate) fn close_for_test(&self) {
        self.channel.close();
    }

    pub fn publish(&self, revision: ProjectRevision) -> Result<(), wasm_bindgen::JsValue> {
        self.channel.post_message(&wasm_bindgen::JsValue::from_str(
            &revision.value().to_string(),
        ))
    }

    pub fn observed_revision(&self) -> ProjectRevision {
        ProjectRevision::new(self.observed_generation.get())
    }

    pub fn has_external_generation(&self, current: ProjectRevision) -> bool {
        self.observed_generation.get() > current.value()
    }
}

impl Drop for WebProjectGenerationChannel {
    fn drop(&mut self) {
        self.channel.close();
    }
}

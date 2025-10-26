use std::any::{Any, TypeId};
use std::collections::HashMap;

use super::{
    component::{Component, Resource},
    entity::Entity,
};

type ComponentMap = HashMap<Entity, Box<dyn Any + Send + Sync>>;

/// Storage for entities, their components, and global resources.
#[derive(Default)]
pub struct World {
    next_entity: u64,
    components: HashMap<TypeId, ComponentMap>,
    resources: HashMap<TypeId, Box<dyn Any + Send + Sync>>,
}

impl World {
    /// Create an empty world.
    pub fn new() -> Self {
        Self::default()
    }

    /// Spawn a new entity and return its identifier.
    pub fn spawn(&mut self) -> Entity {
        let entity = Entity(self.next_entity);
        self.next_entity += 1;
        entity
    }

    /// Remove an entity and all associated components.
    pub fn despawn(&mut self, entity: Entity) {
        for storage in self.components.values_mut() {
            storage.remove(&entity);
        }
    }

    /// Attach (or replace) a component on an entity.
    pub fn insert_component<T: Component>(&mut self, entity: Entity, component: T) {
        self.components
            .entry(TypeId::of::<T>())
            .or_insert_with(HashMap::new)
            .insert(entity, Box::new(component));
    }

    /// Immutable lookup of a component value.
    pub fn get_component<T: Component>(&self, entity: Entity) -> Option<&T> {
        self.components
            .get(&TypeId::of::<T>())
            .and_then(|storage| storage.get(&entity))
            .and_then(|value| value.downcast_ref::<T>())
    }

    /// Mutable lookup of a component value.
    pub fn get_component_mut<T: Component>(&mut self, entity: Entity) -> Option<&mut T> {
        self.components
            .get_mut(&TypeId::of::<T>())
            .and_then(|storage| storage.get_mut(&entity))
            .and_then(|value| value.downcast_mut::<T>())
    }

    /// Iterate over all entities that contain component `T`.
    pub fn query<T: Component>(&self) -> Vec<(Entity, &T)> {
        self.components
            .get(&TypeId::of::<T>())
            .map(|storage| {
                storage
                    .iter()
                    .filter_map(|(entity, value)| {
                        value
                            .downcast_ref::<T>()
                            .map(|component| (*entity, component))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Iterate over all entities that contain both components `A` and `B`.
    pub fn query2<A: Component, B: Component>(&self) -> Vec<(Entity, &A, &B)> {
        let storage_a = match self.components.get(&TypeId::of::<A>()) {
            Some(storage) => storage,
            None => return Vec::new(),
        };
        let storage_b = match self.components.get(&TypeId::of::<B>()) {
            Some(storage) => storage,
            None => return Vec::new(),
        };

        storage_a
            .iter()
            .filter_map(|(entity, value_a)| {
                let value_b = storage_b.get(entity)?;
                Some((
                    *entity,
                    value_a.downcast_ref::<A>()?,
                    value_b.downcast_ref::<B>()?,
                ))
            })
            .collect()
    }

    /// Insert or replace a resource.
    pub fn insert_resource<R: Resource>(&mut self, resource: R) {
        self.resources.insert(TypeId::of::<R>(), Box::new(resource));
    }

    /// Remove and return a resource.
    pub fn remove_resource<R: Resource>(&mut self) -> Option<R> {
        self.resources
            .remove(&TypeId::of::<R>())
            .and_then(|boxed| boxed.downcast::<R>().ok())
            .map(|boxed| *boxed)
    }

    /// Immutable resource lookup.
    pub fn resource<R: Resource>(&self) -> Option<&R> {
        self.resources
            .get(&TypeId::of::<R>())
            .and_then(|value| value.downcast_ref::<R>())
    }

    /// Mutable resource lookup.
    pub fn resource_mut<R: Resource>(&mut self) -> Option<&mut R> {
        self.resources
            .get_mut(&TypeId::of::<R>())
            .and_then(|value| value.downcast_mut::<R>())
    }
}

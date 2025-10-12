use math::core::{Mat4, Point3, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(usize);

#[derive(Debug, Clone)]
pub struct SceneNode {
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub local_transform: Mat4,
    pub world_transform: Mat4,
}

impl SceneNode {
    pub fn new(transform: Mat4) -> Self {
        Self {
            parent: None,
            children: Vec::new(),
            local_transform: transform,
            world_transform: transform,
        }
    }
}

#[derive(Default)]
pub struct SceneGraph {
    nodes: Vec<SceneNode>,
}

impl SceneGraph {
    pub fn add_node(&mut self, parent: Option<NodeId>, transform: Mat4) -> NodeId {
        let id = NodeId(self.nodes.len());
        let mut node = SceneNode::new(transform);
        node.parent = parent;
        if let Some(parent_id) = parent {
            if let Some(parent_node) = self.nodes.get_mut(parent_id.0) {
                parent_node.children.push(id);
                node.world_transform = parent_node.world_transform.mul_mat4(&node.local_transform);
            }
        }
        self.nodes.push(node);
        id
    }

    pub fn update_world_transforms(&mut self) {
        for idx in 0..self.nodes.len() {
            let world = match self.nodes[idx].parent {
                Some(parent) => {
                    let parent_world = self.nodes[parent.0].world_transform;
                    parent_world.mul_mat4(&self.nodes[idx].local_transform)
                }
                None => self.nodes[idx].local_transform,
            };
            self.nodes[idx].world_transform = world;
        }
    }

    pub fn node_transform(&self, id: NodeId) -> Option<&Mat4> {
        self.nodes.get(id.0).map(|node| &node.world_transform)
    }
}

pub fn look_at(target: Point3, eye: Point3, up: Vec3) -> Mat4 {
    Mat4::look_at_rh(eye, target, up)
}

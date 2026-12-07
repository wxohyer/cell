# cell_permission

`cell_permission` 是 Cell 的平台无关授权内核。它定义类型化主体 ID、能力、层级作用域、
角色/用户组规则、条件和确定性判定，不负责登录、网络、存储、加密或领域 UI。

```rust
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_permission::{
    AuthorizationRequest, CapabilityId, Effect, PolicyRule, PolicySet, PrincipalContext,
    ScopePath, SubjectSelector,
};

let mut ids = SequenceIdGenerator::default();
let principal = PrincipalContext::new(ids.generate());
let mut policies = PolicySet::new();
policies.insert(PolicyRule::new(
    ids.generate(),
    SubjectSelector::Principal(principal.principal()),
    "asset.view".parse::<CapabilityId>()?,
    "project/demo".parse::<ScopePath>()?,
    Effect::Allow,
))?;

let capability = "asset.view".parse()?;
let scope = "project/demo/asset/42".parse()?;
let decision = policies.authorize(AuthorizationRequest::new(
    &principal,
    &capability,
    &scope,
));
assert!(decision.is_allowed());
# Ok::<(), Box<dyn std::error::Error>>(())
```

详细边界见[统一权限系统](../docs/architecture/permission-system.md)。

## 验证

```bash
cargo test --locked -p cell_permission
cargo check --locked -p cell_permission --target wasm32-unknown-unknown
```

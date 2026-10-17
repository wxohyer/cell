mod common;
use cell_blueprint_function_wasm::{ModuleSection, ValidatedModule, profile::BUFFER_IMPORTS};
use std::borrow::Cow;
use wasm_encoder::*;

fn buffer_module(imports: &[(&str, &str, usize)], profile: &str, bad_export: bool) -> Vec<u8> {
    let mut m = Module::new();
    let mut types = TypeSection::new();
    for n in 0..=4 {
        types.ty().function(vec![ValType::I32; n], [ValType::I32]);
    }
    m.section(&types);
    let mut im = ImportSection::new();
    for (module, name, n) in imports {
        im.import(module, name, EntityType::Function(*n as u32));
    }
    m.section(&im);
    let mut fs = FunctionSection::new();
    fs.function(0).function(1);
    m.section(&fs);
    let mut ms = MemorySection::new();
    ms.memory(MemoryType {
        minimum: 1,
        maximum: Some(512),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    m.section(&ms);
    let mut ex = ExportSection::new();
    ex.export("memory", ExportKind::Memory, 0)
        .export(
            "cell_buffer_abi_version",
            ExportKind::Func,
            imports.len() as u32,
        )
        .export(
            if bad_export {
                "cell_invoke"
            } else {
                "cell_buffer_invoke"
            },
            ExportKind::Func,
            imports.len() as u32 + 1,
        );
    m.section(&ex);
    let mut code = CodeSection::new();
    for _ in 0..2 {
        let mut f = Function::new([]);
        f.instruction(&Instruction::I32Const(1))
            .instruction(&Instruction::End);
        code.function(&f);
    }
    m.section(&code);
    let mut section = common::section();
    section.profile = profile.into();
    let bytes = section.canonical_bytes().unwrap();
    m.section(&CustomSection {
        name: Cow::Borrowed("cell.blueprint.functions.v1"),
        data: Cow::Borrowed(&bytes),
    });
    m.finish()
}
fn imports() -> Vec<(&'static str, &'static str, usize)> {
    BUFFER_IMPORTS
        .iter()
        .map(|(n, p)| ("cell.buffer.v1", *n, *p))
        .collect()
}
#[test]
fn buffer_requires_exact_eight_imports_and_distinct_exports() {
    let correct = imports();
    let module = buffer_module(&correct, "cell.buffer.v1", false);
    let verified = ValidatedModule::validate(module.clone().into()).unwrap();
    assert_eq!(verified.section().profile, "cell.buffer.v1");
    assert_eq!(
        ModuleSection::decode(&verified.section().canonical_bytes().unwrap()).unwrap(),
        *verified.section()
    );
    assert!(
        ValidatedModule::validate(buffer_module(&correct, "cell.scalar.v1", false).into()).is_err()
    );
    for i in 0..8 {
        let mut wrong = correct.clone();
        wrong[i].0 = "env";
        assert!(
            ValidatedModule::validate(buffer_module(&wrong, "cell.buffer.v1", false).into())
                .is_err()
        );
        let mut wrong = correct.clone();
        wrong[i].1 = "unknown";
        assert!(
            ValidatedModule::validate(buffer_module(&wrong, "cell.buffer.v1", false).into())
                .is_err()
        );
        let mut wrong = correct.clone();
        wrong[i].2 = (wrong[i].2 + 1) % 5;
        assert!(
            ValidatedModule::validate(buffer_module(&wrong, "cell.buffer.v1", false).into())
                .is_err()
        );
        let mut wrong = correct.clone();
        wrong.remove(i);
        assert!(
            ValidatedModule::validate(buffer_module(&wrong, "cell.buffer.v1", false).into())
                .is_err()
        );
    }
    let mut duplicate = correct.clone();
    duplicate[1] = duplicate[0];
    assert!(
        ValidatedModule::validate(buffer_module(&duplicate, "cell.buffer.v1", false).into())
            .is_err()
    );
    assert!(
        ValidatedModule::validate(buffer_module(&correct, "cell.buffer.v1", true).into()).is_err()
    );
}

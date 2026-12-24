//! `eui_check`：面向人及 AI Agent 的声明式 UI（XML/CSS）静态校验与 Schema 导出 CLI。
//!
//! 无需打开窗口或编译应用即可完成语法、结构、布局 Slot 与样式字段校验，或导出
//! 机器可读的控件 Schema JSON / Markdown 速查表。

#[cfg(not(target_arch = "wasm32"))]
mod cli {
    use std::fs;
    use std::path::PathBuf;
    use std::process::ExitCode;

    use eui::declarative::{
        StyleSheet, UiDocument, WidgetFactoryRegistry, validate_layout_document,
    };

    #[derive(Default)]
    struct Args {
        xml: Option<PathBuf>,
        css: Option<PathBuf>,
        json: bool,
        dump_schema: bool,
        dump_markdown: bool,
    }

    fn parse_args() -> Result<Args, String> {
        let mut args = Args::default();
        let mut iter = std::env::args().skip(1);
        while let Some(flag) = iter.next() {
            match flag.as_str() {
                "--xml" => {
                    let path = iter
                        .next()
                        .ok_or_else(|| "--xml requires a file path".to_owned())?;
                    args.xml = Some(PathBuf::from(path));
                }
                "--css" => {
                    let path = iter
                        .next()
                        .ok_or_else(|| "--css requires a file path".to_owned())?;
                    args.css = Some(PathBuf::from(path));
                }
                "--json" => args.json = true,
                "--dump-schema" => args.dump_schema = true,
                "--dump-markdown" => args.dump_markdown = true,
                "-h" | "--help" => {
                    eprintln!(
                        "Usage:\n  \
                         eui_check --xml <file.eui.xml> [--css <file.eui.css>] [--json]\n  \
                         eui_check --dump-schema\n  \
                         eui_check --dump-markdown"
                    );
                    std::process::exit(0);
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }
        Ok(args)
    }

    fn validate_file(args: &Args, registry: &WidgetFactoryRegistry) -> Result<Vec<String>, String> {
        let mut errors = Vec::new();
        let xml_path = args
            .xml
            .as_ref()
            .ok_or_else(|| "missing --xml <path> (or pass --dump-schema / --dump-markdown)".to_owned())?;
        let xml_source =
            fs::read_to_string(xml_path).map_err(|err| format!("{}: {err}", xml_path.display()))?;
        let doc = match UiDocument::parse(&xml_source) {
            Ok(doc) => doc,
            Err(err) => {
                errors.push(format!("{}: {err}", xml_path.display()));
                return Ok(errors);
            }
        };

        let css_source = if let Some(css_path) = &args.css {
            match fs::read_to_string(css_path) {
                Ok(src) => Some(src),
                Err(err) => {
                    errors.push(format!("{}: {err}", css_path.display()));
                    None
                }
            }
        } else {
            None
        };
        let sheet = if let Some(src) = css_source.as_deref() {
            match StyleSheet::parse(src) {
                Ok(sheet) => sheet,
                Err(err) => {
                    errors.push(format!("css: {err}"));
                    StyleSheet::default()
                }
            }
        } else {
            StyleSheet::default()
        };

        let theme = eui::Theme::default();
        let report = validate_layout_document(&doc, &sheet, registry, &theme);
        for diag in &report.diagnostics {
            errors.push(format!("{diag:?}"));
        }
        let mut pending = vec![&doc.root];
        while let Some(element) = pending.pop() {
            if is_parent_wrapper_tag(&element.tag) {
                continue;
            }
            if !registry.contains(&element.tag) {
                errors.push(format!("unknown widget tag <{}>", element.tag));
            } else if let Err(err) = registry.validate_author_properties(element) {
                errors.push(err.to_string());
            }
            pending.extend(element.children.iter().rev());
        }
        Ok(errors)
    }

    /// 这些标签由各自父容器工厂专用解析，不作为独立顶层工厂注册。
    fn is_parent_wrapper_tag(tag: &str) -> bool {
        matches!(
            tag,
            "Option"
                | "Item"
                | "BreadcrumbItem"
                | "ListItem"
                | "TreeNode"
                | "MenuItem"
                | "SubMenu"
                | "MenuGroup"
                | "MenuDivider"
                | "InspectorCategory"
                | "Category"
                | "InspectorProperty"
                | "Property"
                | "Tab"
                | "CollapseItem"
                | "HeaderExtra"
                | "Content"
                | "GlobalOverlays"
                | "Top"
                | "Bottom"
                | "Left"
                | "Right"
                | "Center"
                | "SplitterPanel"
                | "DescriptionItem"
                | "FormItem"
        )
    }

    pub fn run() -> ExitCode {
        let args = match parse_args() {
            Ok(args) => args,
            Err(err) => {
                eprintln!("eui_check error: {err}");
                return ExitCode::FAILURE;
            }
        };
        let registry = WidgetFactoryRegistry::new();
        if args.dump_schema {
            let schema = registry.export_agent_schema_json();
            println!(
                "{}",
                serde_json::to_string_pretty(&schema).expect("serialize schema json")
            );
            return ExitCode::SUCCESS;
        }
        if args.dump_markdown {
            print!("{}", registry.export_agent_markdown());
            return ExitCode::SUCCESS;
        }
        match validate_file(&args, &registry) {
            Ok(errors) => {
                if args.json {
                    let payload = serde_json::json!({
                        "ok": errors.is_empty(),
                        "error_count": errors.len(),
                        "errors": errors,
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).expect("serialize result json")
                    );
                } else if errors.is_empty() {
                    println!("OK");
                } else {
                    for err in &errors {
                        eprintln!("ERROR: {err}");
                    }
                }
                if errors.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(err) => {
                if args.json {
                    let payload = serde_json::json!({
                        "ok": false,
                        "error_count": 1,
                        "errors": [err],
                    });
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).expect("serialize error json")
                    );
                } else {
                    eprintln!("eui_check error: {err}");
                }
                ExitCode::FAILURE
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn main() -> std::process::ExitCode {
    cli::run()
}

#[cfg(target_arch = "wasm32")]
fn main() {}

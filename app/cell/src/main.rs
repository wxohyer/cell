#[cfg(not(target_arch = "wasm32"))]
fn main() {
    if let Err(error) = main_native() {
        eprintln!("Cell: {error}");
        std::process::exit(1);
    }
}
#[cfg(target_arch = "wasm32")]
fn main() {
    if let Err(error) = cell::web::run() {
        log::error!("Cell Web: {error}");
    }
}
#[cfg(not(target_arch = "wasm32"))]
fn main_native() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let mut path = None;
    let mut profile = String::new();
    let mut mode = "run";
    let mut ticks = 120u32;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--inspect" => mode = "inspect",
            "--verify" => mode = "verify",
            "--headless" => mode = "headless",
            "--profile" => profile = args.next().ok_or("--profile缺少目标标识")?,
            "--ticks" => {
                ticks = args
                    .next()
                    .ok_or("--ticks缺少数量")?
                    .parse()
                    .map_err(|_| "无效ticks")?
            }
            "--help" | "-h" => {
                println!(
                    "Cell 已发布项目运行器\n\n  cell [项目.cellapp] [--profile native]\n  cell --inspect [项目.cellapp]\n  cell --verify [项目.cellapp]\n  cell --headless [项目.cellapp] [--ticks 120]\n\nmacOS 未指定项目时，默认使用自身 .app 的 Contents/Resources/Project.cellapp；显式项目参数优先。\n窗口菜单支持打开、停止、暂停和继续；本版仅提供光栅渲染。"
                );
                return Ok(());
            }
            value if value.starts_with('-') => return Err(format!("未知参数：{value}")),
            value => {
                if path.replace(std::path::PathBuf::from(value)).is_some() {
                    return Err("一次只能指定一个发布项目".into());
                }
            }
        }
    }
    let path = cell::bundled::resolve_project_path(path)?;
    if mode == "headless" {
        return cell::native::run_headless(
            path.as_deref().ok_or("--headless需要发布文件")?,
            profile,
            ticks,
        );
    }
    if mode == "inspect" || mode == "verify" {
        let path = path.as_deref().ok_or("检查需要指定发布文件")?;
        let package = cell::package::open_file(path, &profile, &cell::native::capabilities())?;
        if mode == "verify" {
            package.verify_all()?;
        }
        println!(
            "项目：{}\n内容身份：{}\n目标：{}\n资源：{}\n块：{}\n入口：{}\n校验：{}",
            package.manifest.application.title,
            package.manifest.content_id,
            package.profile,
            package.resources.len(),
            package.manifest.chunks.len(),
            package.manifest.application.entry_resource.asset,
            if mode == "verify" {
                "全部载荷完整性和领域DTO通过；未创建控件/窗口，不代表可实例化或运行验收"
            } else {
                "入口、领域DTO与精确引用通过；未创建控件/窗口"
            }
        );
        return Ok(());
    }
    cell::native::run(path, profile).map_err(|e| e.to_string())
}

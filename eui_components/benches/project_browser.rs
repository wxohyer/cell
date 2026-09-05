use criterion::{BatchSize, Criterion, criterion_group, criterion_main};
use eui_components::{
    ProjectBrowser, ProjectBrowserLocation, ProjectExplorerCapabilities, ProjectExplorerItem,
    ProjectExplorerItemKind, ProjectExplorerItemState, ProjectExplorerModel, ProjectExplorerState,
};

fn project_model(asset_count: usize, folder_count: usize) -> ProjectExplorerModel {
    let mut items = Vec::with_capacity(asset_count + folder_count + 1);
    items.push(ProjectExplorerItem {
        key: "root".into(),
        parent_key: None,
        label: "Performance".into(),
        secondary: None,
        tooltip: None,
        kind: ProjectExplorerItemKind::ProjectRoot,
        state: ProjectExplorerItemState::Clean,
        capabilities: ProjectExplorerCapabilities {
            create: true,
            ..ProjectExplorerCapabilities::default()
        },
    });
    for index in 0..folder_count {
        items.push(ProjectExplorerItem {
            key: format!("folder-{index}"),
            parent_key: Some("root".into()),
            label: format!("Folder {index:05}"),
            secondary: None,
            tooltip: None,
            kind: ProjectExplorerItemKind::Folder,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities {
                create: true,
                rename: true,
                delete: true,
                ..ProjectExplorerCapabilities::default()
            },
        });
    }
    for index in 0..asset_count {
        items.push(ProjectExplorerItem {
            key: format!("asset-{index}"),
            parent_key: if folder_count == 0 {
                Some("root".into())
            } else {
                Some(format!("folder-{}", index % folder_count))
            },
            label: format!("Asset {index:06}"),
            secondary: Some("Image".into()),
            tooltip: None,
            kind: ProjectExplorerItemKind::Image,
            state: ProjectExplorerItemState::Clean,
            capabilities: ProjectExplorerCapabilities {
                rename: true,
                duplicate: true,
                delete: true,
                ..ProjectExplorerCapabilities::default()
            },
        });
    }
    ProjectExplorerModel {
        generation: 1,
        state: ProjectExplorerState::Ready,
        title: "PERFORMANCE".into(),
        message: String::new(),
        items,
        can_undo: false,
        can_redo: false,
    }
}

fn benchmark_model_updates(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("project_browser_model");
    for (name, assets, folders) in [
        ("10k_flat", 10_000, 0),
        ("10k_1k_folders", 10_000, 1_000),
        ("100k_1k_folders", 100_000, 1_000),
    ] {
        let model = project_model(assets, folders);
        group.bench_function(name, |bencher| {
            bencher.iter_batched(
                || model.clone(),
                |model| {
                    let mut browser = ProjectBrowser::new();
                    browser.set_model(model).unwrap();
                    std::hint::black_box(browser.visible_item_count());
                },
                BatchSize::LargeInput,
            );
        });
    }
    group.finish();
}

fn benchmark_navigation_and_stable_update(criterion: &mut Criterion) {
    let model = project_model(10_000, 1_000);
    criterion.bench_function("project_browser_navigate_10k", |bencher| {
        bencher.iter_batched(
            || {
                let mut browser = ProjectBrowser::new();
                browser.set_model(model.clone()).unwrap();
                browser
            },
            |mut browser| {
                browser.navigate_to(ProjectBrowserLocation {
                    source_id: "project".into(),
                    entry_key: "folder-500".into(),
                });
                std::hint::black_box(browser.visible_item_count());
            },
            BatchSize::LargeInput,
        );
    });

    criterion.bench_function("project_browser_single_rename_10k", |bencher| {
        bencher.iter_batched(
            || {
                let mut browser = ProjectBrowser::new();
                browser.set_model(model.clone()).unwrap();
                (browser, model.clone())
            },
            |(mut browser, mut next)| {
                next.generation += 1;
                next.items.last_mut().unwrap().label = "Renamed Asset".into();
                browser.set_model(next).unwrap();
                std::hint::black_box(browser.visible_item_count());
            },
            BatchSize::LargeInput,
        );
    });
}

criterion_group!(
    benches,
    benchmark_model_updates,
    benchmark_navigation_and_stable_update
);
criterion_main!(benches);

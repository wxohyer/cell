//! 最近项目列表持久化、去重与并发合并单元测试。

use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::sync::Arc;
fn record(index: usize) -> ProjectStoreRecord {
    ProjectStoreRecord {
        project_id: SystemIdGenerator.generate(),
        name: "同名 引擎".into(),
        locator: ProjectLocator::DesktopPath(
            std::path::Path::new("/tmp/项目 空格").join(format!("{index}.cell")),
        ),
    }
}
#[test]
fn recent_projects_persist_deduplicate_promote_and_bound_to_ten() {
    let temp = tempfile::tempdir().unwrap();
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path());
    assert!(
        pollster::block_on(provider.list_recent_projects())
            .unwrap()
            .is_empty()
    );
    let records: Vec<_> = (0..12).map(record).collect();
    for record in &records {
        pollster::block_on(provider.remember_recent_project(record.clone())).unwrap();
    }
    let reopened = DesktopProjectStoreProvider::with_user_state_root(temp.path());
    let list = pollster::block_on(reopened.list_recent_projects()).unwrap();
    assert_eq!(list.len(), 10);
    assert_eq!(list[0], records[11]);
    assert_eq!(list[9], records[2]);
    pollster::block_on(reopened.remember_recent_project(records[5].clone())).unwrap();
    let list = pollster::block_on(provider.list_recent_projects()).unwrap();
    assert_eq!(list[0], records[5]);
    assert_eq!(
        list.iter()
            .filter(|r| r.locator == records[5].locator)
            .count(),
        1
    );
}
#[test]
fn recent_projects_independent_providers_merge_concurrent_updates_and_reject_corruption() {
    let temp = tempfile::tempdir().unwrap();
    let workers: Vec<_> = (0..8)
        .map(|i| {
            let provider = Arc::new(DesktopProjectStoreProvider::with_user_state_root(
                temp.path(),
            ));
            std::thread::spawn(move || {
                pollster::block_on(provider.remember_recent_project(record(i))).unwrap()
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let provider = DesktopProjectStoreProvider::with_user_state_root(temp.path());
    assert_eq!(
        pollster::block_on(provider.list_recent_projects())
            .unwrap()
            .len(),
        8
    );
    std::fs::write(temp.path().join("recent-projects.json"), vec![b'x'; 65537]).unwrap();
    assert!(pollster::block_on(provider.list_recent_projects()).is_err());
    assert!(pollster::block_on(provider.remember_recent_project(record(10))).is_err());
    assert_eq!(
        std::fs::metadata(temp.path().join("recent-projects.json"))
            .unwrap()
            .len(),
        65537
    );
}

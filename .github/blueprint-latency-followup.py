from pathlib import Path
p=Path('app/cell_editor/src/blueprint_surface.rs'); s=p.read_text()
old='''        assert_eq!(graph.node(first).unwrap().title, "浮点常量");
        assert!(views.begin_rename(&mut scene));'''
new='''        assert_eq!(graph.node(first).unwrap().title, "浮点常量");
        // A dispatched field is not a fresh author baseline. Acknowledge the first
        // rename before starting a second, just as the real document host does.
        assert!(!views.begin_rename(&mut scene));
        views.move_submission_result(&edits[0], true);
        let mut context = edits[0].context;
        context.project_revision = cell_project::ProjectRevision::new(context.project_revision.value() + 1);
        context.document_revision += 1;
        let mut confirmed = (*graph).clone();
        confirmed.node_mut(first).unwrap().title = "Renamed node".into();
        views.set_edit_context(Some(context), false, false);
        views.sync_author_snapshot(Arc::new(confirmed), context, Some(first), "confirmed".into());
        views.invalidate_changed_views(&mut scene);
        assert!(views.begin_rename(&mut scene));'''
assert s.count(old)==1;s=s.replace(old,new)
p.write_text(s)
p=Path('project/src/external_hash_cache.rs');s=p.read_text()
s=s.replace('use std::collections::BTreeMap;','use std::collections::BTreeMap;\n\n// Match the scan entry limit plus the four root metadata files, even after failed scans.\nconst MAX_OBSERVATIONS: usize = 100_004;')
old='''        if let Some(identity) = identity {
            self.entries.insert(path, (identity, hash));'''
new='''        if let Some(identity) = identity {
            if self.entries.len() < MAX_OBSERVATIONS || self.entries.contains_key(&path) {
                self.entries.insert(path, (identity, hash));
            }'''
assert s.count(old)==1;s=s.replace(old,new)
pos=s.index('    #[test]\n    fn unavailable_identity_never_reuses_or_installs_a_hash')
s=s[:pos]+'''    #[test]
    fn interrupted_scans_cannot_grow_the_observation_cache_without_bound() {
        let mut cache = ScanCache::default();
        let identity = FileIdentity { device: 1, inode: 2, size: 3,
            modified: (4, 5), changed: (6, 7) };
        for index in 0..MAX_OBSERVATIONS + 4 {
            cache.insert(index.to_string(), Some(identity.clone()), FileStamp { hash: [0; 32] });
        }
        assert_eq!(cache.entries.len(), MAX_OBSERVATIONS);
        let updated = FileStamp { hash: [1; 32] };
        cache.insert("0".into(), Some(identity.clone()), updated);
        assert_eq!(cache.get("0", Some(&identity)), Some(updated));
    }

'''+s[pos:];p.write_text(s)
p=Path('app/cell_editor/docs/blueprint-property-latency.md');s=p.read_text()
s=s.replace('不在主线程重复查询整棵 Explorer。','不在 Native 输入线程重复查询整棵 Explorer。')
s=s.replace('cargo test --locked -p cell_project --lib prepared','cargo test --locked -p cell_project --test desktop_open\ncargo test --locked -p cell_project --test domain_relations prepared')
s=s.replace('新增、删除和符号链接。事务回执','新增、删除和符号链接；观察缓存有条目上限，失败扫描也不能无限累积。事务回执')
s += '\nWeb 仍由 spawn_local 驱动异步任务，并未新增 Web Worker；wasm 编译检查不代表浏览器 CPU 峰值已实测。\n'
p.write_text(s)

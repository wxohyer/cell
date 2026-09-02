use std::path::{Path, PathBuf};

use crate::error::DocError;
use crate::history::History;
use crate::model::Project;
use crate::storage::{ProjectLoader, ProjectSaver};

pub struct ProjectRepository {
    root: PathBuf,
    project: Project,
    history: History,
}

impl ProjectRepository {
    pub fn load(root: impl AsRef<Path>) -> Result<Self, DocError> {
        let root_buf = root.as_ref().to_path_buf();
        let project = ProjectLoader::load(&root_buf)?;
        Ok(Self {
            root: root_buf,
            project,
            history: History::new(),
        })
    }

    pub fn create(root: impl AsRef<Path>, mut project: Project) -> Result<Self, DocError> {
        let root_buf = root.as_ref().to_path_buf();
        project.touch();
        ProjectSaver::save(&project, &root_buf)?;
        Ok(Self {
            root: root_buf,
            project,
            history: History::new(),
        })
    }

    pub fn project(&self) -> &Project {
        &self.project
    }

    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.project
    }

    pub fn transaction(&mut self) -> ProjectTransaction<'_> {
        ProjectTransaction {
            snapshot: self.project.clone(),
            repository: self,
            committed: false,
        }
    }

    pub fn undo(&mut self) -> Result<bool, DocError> {
        let Some(previous) = self.history.undo(&self.project) else {
            return Ok(false);
        };
        self.project = previous;

        if let Err(error) = ProjectSaver::save(&self.project, &self.root) {
            self.project = self
                .history
                .redo(&self.project)
                .expect("a failed undo must be reversible");
            return Err(error);
        }

        Ok(true)
    }

    pub fn redo(&mut self) -> Result<bool, DocError> {
        let Some(next) = self.history.redo(&self.project) else {
            return Ok(false);
        };
        self.project = next;

        if let Err(error) = ProjectSaver::save(&self.project, &self.root) {
            self.project = self
                .history
                .undo(&self.project)
                .expect("a failed redo must be reversible");
            return Err(error);
        }

        Ok(true)
    }
}

pub struct ProjectTransaction<'a> {
    snapshot: Project,
    repository: &'a mut ProjectRepository,
    committed: bool,
}

impl<'a> ProjectTransaction<'a> {
    pub fn project(&self) -> &Project {
        &self.repository.project
    }

    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.repository.project
    }

    pub fn commit(mut self) -> Result<(), DocError> {
        if self.committed {
            return Err(DocError::InvalidTransactionState(
                "transaction already committed".into(),
            ));
        }
        self.repository.project.touch();
        ProjectSaver::save(&self.repository.project, &self.repository.root)?;
        self.repository.history.record(&self.snapshot);
        self.committed = true;
        Ok(())
    }

    pub fn rollback(mut self) {
        if !self.committed {
            self.repository.project = self.snapshot.clone();
            self.committed = true;
        }
    }
}

impl<'a> Drop for ProjectTransaction<'a> {
    fn drop(&mut self) {
        if !self.committed {
            self.repository.project = self.snapshot.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Canvas, Document, Node, NodeKind, Point};
    use serde_json::json;
    use std::fs;
    use tempfile::tempdir;

    #[test]
    fn transaction_commit_and_persist() {
        let tmp = tempdir().unwrap();

        let mut project = Project::new("Sample");
        let mut doc = Document::new("Doc");
        let mut canvas = Canvas::new("Root", 1920.0, 1080.0);
        canvas
            .nodes
            .push(Node::new(NodeKind::Blueprint, Point::new(0.0, 0.0)));
        doc.canvases.push(canvas);
        let doc_id = doc.id;
        project.add_document(doc);

        let mut repo = ProjectRepository::create(tmp.path(), project).unwrap();

        {
            let mut tx = repo.transaction();
            let document = tx.project_mut().get_document_mut(&doc_id).unwrap();
            document.description = Some("Updated".into());
            tx.commit().unwrap();
        }

        let reloaded = ProjectRepository::load(tmp.path()).unwrap();
        let document = reloaded.project().get_document(&doc_id).unwrap();
        assert_eq!(document.description.as_deref(), Some("Updated"));
    }

    #[test]
    fn undo_redo_roundtrip() {
        let tmp = tempdir().unwrap();

        let mut project = Project::new("Undo");
        let mut doc = Document::new("Doc");
        doc.metadata.insert("key".into(), json!("value"));
        let doc_id = doc.id;
        project.add_document(doc);

        let mut repo = ProjectRepository::create(tmp.path(), project).unwrap();

        {
            let mut tx = repo.transaction();
            let document = tx.project_mut().get_document_mut(&doc_id).unwrap();
            document.description = Some("first".into());
            tx.commit().unwrap();
        }

        assert!(repo.undo().unwrap());
        assert!(repo.redo().unwrap());
        let doc = repo.project().get_document(&doc_id).unwrap();
        assert_eq!(doc.description.as_deref(), Some("first"));
    }

    #[test]
    fn rollback_on_drop_reverts_changes() {
        let tmp = tempdir().unwrap();

        let mut project = Project::new("Rollback");
        let doc = Document::new("Doc");
        let doc_id = doc.id;
        project.add_document(doc);

        let mut repo = ProjectRepository::create(tmp.path(), project).unwrap();

        {
            let mut tx = repo.transaction();
            let document = tx.project_mut().get_document_mut(&doc_id).unwrap();
            document.description = Some("should rollback".into());
            // drop without commit
        }

        let doc = repo.project().get_document(&doc_id).unwrap();
        assert!(doc.description.is_none());
    }

    #[test]
    fn failed_undo_and_redo_restore_repository_state() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("project.cell");
        let blocked_parent = tmp.path().join("not-a-directory");

        let mut project = Project::new("Failure rollback");
        let doc = Document::new("Doc");
        let doc_id = doc.id;
        project.add_document(doc);

        let mut repo = ProjectRepository::create(&root, project).unwrap();
        {
            let mut tx = repo.transaction();
            tx.project_mut()
                .get_document_mut(&doc_id)
                .unwrap()
                .description = Some("committed".into());
            tx.commit().unwrap();
        }

        let committed = repo.project().clone();
        fs::write(&blocked_parent, "block project directory creation").unwrap();
        repo.root = blocked_parent.join("project.cell");

        assert!(matches!(repo.undo(), Err(DocError::Storage(_))));
        assert_eq!(repo.project(), &committed);
        assert!(repo.history.can_undo());
        assert!(!repo.history.can_redo());

        repo.root = root.clone();
        assert!(repo.undo().unwrap());

        let undone = repo.project().clone();
        repo.root = blocked_parent.join("project.cell");

        assert!(matches!(repo.redo(), Err(DocError::Storage(_))));
        assert_eq!(repo.project(), &undone);
        assert!(!repo.history.can_undo());
        assert!(repo.history.can_redo());

        repo.root = root;
        assert!(repo.redo().unwrap());
        assert_eq!(repo.project(), &committed);
    }
}

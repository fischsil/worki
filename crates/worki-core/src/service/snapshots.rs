use super::*;

type SnapshotKey = (SnapshotEngine, String);

impl ProjectService {
    /// Snapshots on this machine: ones worki saved or named `worki-…`, and ones a setting starts
    /// environments from, newest first. Engines that aren't running are left out.
    pub async fn snapshots(&self) -> Result<Vec<Snapshot>> {
        let users = self.snapshot_users()?;
        let recorded = self.snapshot_keys(SNAPSHOTS_KEY)?;
        let found = blocking(|| {
            Ok(SnapshotEngine::ALL
                .into_iter()
                .flat_map(|engine| {
                    let templates = engine
                        .isolation()
                        .backend()
                        .template_details()
                        .unwrap_or_default();
                    templates.into_iter().map(move |t| (engine, t))
                })
                .collect::<Vec<_>>())
        })
        .await?;
        let mut snapshots: Vec<Snapshot> = found
            .into_iter()
            .filter(|(engine, t)| {
                let key = (*engine, t.name.clone());
                (t.name.starts_with("worki-") && t.name != worki_isolation::DEFAULT_CONTAINER_IMAGE)
                    || recorded.contains(&key)
                    || users.iter().any(|(used, _)| *used == key)
            })
            .map(|(engine, t)| Snapshot {
                used_by: users
                    .iter()
                    .filter(|((e, n), _)| *e == engine && *n == t.name)
                    .map(|(_, by)| by.clone())
                    .collect(),
                engine,
                name: t.name,
                created: t.created,
                size: t.size,
            })
            .collect();
        snapshots
            .sort_by(|a, b| (b.created, &b.name, b.engine).cmp(&(a.created, &a.name, a.engine)));
        snapshots.dedup_by(|a, b| a.engine == b.engine && a.name == b.name);
        Ok(snapshots)
    }

    /// Removes a snapshot no setting starts environments from anymore.
    pub async fn delete_snapshot(&self, engine: SnapshotEngine, name: &str) -> Result<()> {
        let key = (engine, name.to_owned());
        let users: Vec<String> = self
            .snapshot_users()?
            .into_iter()
            .filter(|(used, _)| *used == key)
            .map(|(_, by)| by)
            .collect();
        if !users.is_empty() {
            return Err(Error::Isolation(format!(
                "{name} is still used by {}; pick another isolation there first",
                users.join(", ")
            )));
        }
        let tag = name.to_owned();
        blocking(move || engine.isolation().backend().delete_template(&tag)).await?;
        for list in [SNAPSHOTS_KEY, USED_SNAPSHOTS_KEY] {
            let mut keys = self.snapshot_keys(list)?;
            keys.retain(|k| *k != key);
            self.store.set_setting(list, &keys)?;
        }
        Ok(())
    }

    /// Every setting that starts new environments from a snapshot, with who it belongs to.
    fn snapshot_users(&self) -> Result<Vec<(SnapshotKey, String)>> {
        let global = self.isolation_settings()?.default;
        let projects: Vec<Project> = self
            .list_projects()?
            .into_iter()
            .filter(|p| p.remote.is_none())
            .collect();
        let mut users = Vec::new();
        users.extend(
            SnapshotEngine::snapshot_of(&global).map(|s| (s, "The default isolation".to_owned())),
        );
        for p in &projects {
            if p.isolation != ProjectIsolation::Inherit {
                users.extend(
                    SnapshotEngine::snapshot_of(&p.isolation.resolve(&global))
                        .map(|s| (s, p.name.clone())),
                );
            }
        }
        for (path, choice) in self.worktree_choices()? {
            if choice == ProjectIsolation::Inherit {
                continue;
            }
            let folder = Path::new(&path);
            let by = match (
                projects.iter().find(|p| p.contains(folder)),
                folder.file_name(),
            ) {
                (Some(project), Some(name)) => {
                    format!("{} › {}", project.name, name.to_string_lossy())
                }
                _ => path.clone(),
            };
            users.extend(SnapshotEngine::snapshot_of(&choice.resolve(&global)).map(|s| (s, by)));
        }
        for job in self.jobs()? {
            let Some(project) = projects.iter().find(|p| p.id == job.project_id) else {
                continue;
            };
            if job.spec.isolation != ProjectIsolation::Inherit {
                users.extend(
                    SnapshotEngine::snapshot_of(&job.spec.isolation.resolve(&global))
                        .map(|s| (s, format!("{} › job {}", project.name, job.spec.name))),
                );
            }
        }
        Ok(users)
    }

    pub(super) fn record_snapshot(&self, saved: &Isolation) -> Result<()> {
        let Some(key) = SnapshotEngine::snapshot_of(saved) else {
            return Ok(());
        };
        let mut used = self.snapshot_keys(USED_SNAPSHOTS_KEY)?;
        used.retain(|k| *k != key);
        self.store.set_setting(USED_SNAPSHOTS_KEY, &used)?;
        let mut saved = self.snapshot_keys(SNAPSHOTS_KEY)?;
        if !saved.contains(&key) {
            saved.push(key);
        }
        self.store.set_setting(SNAPSHOTS_KEY, &saved)
    }

    /// Snapshots to delete: worki saved them, a setting started environments from them, and none
    /// does anymore. One that was never used stays, as it was saved to be picked later. Those of
    /// engines that aren't running are left for the next time.
    pub async fn abandoned_snapshots(&self) -> Result<Vec<SnapshotKey>> {
        let abandoned = self.note_snapshot_use()?;
        if abandoned.is_empty() {
            return Ok(abandoned);
        }
        blocking(move || {
            let mut found = Vec::new();
            for engine in SnapshotEngine::ALL {
                if !abandoned.iter().any(|(e, _)| *e == engine) {
                    continue;
                }
                match engine.isolation().backend().templates() {
                    Ok(names) => found.extend(names.into_iter().map(|n| (engine, n))),
                    Err(e) => tracing::warn!("listing snapshots: {e:#}"),
                }
            }
            Ok(abandoned
                .into_iter()
                .filter(|key| found.contains(key))
                .collect())
        })
        .await
    }

    fn note_snapshot_use(&self) -> Result<Vec<SnapshotKey>> {
        self.forget_missing_worktrees()?;
        let saved = self.snapshot_keys(SNAPSHOTS_KEY)?;
        let in_use: Vec<SnapshotKey> = self.snapshot_users()?.into_iter().map(|(k, _)| k).collect();
        let mut used = self.snapshot_keys(USED_SNAPSHOTS_KEY)?;
        let before = used.len();
        push_unique(
            &mut used,
            in_use.iter().filter(|k| saved.contains(k)).cloned(),
        );
        if used.len() != before {
            self.store.set_setting(USED_SNAPSHOTS_KEY, &used)?;
        }
        used.retain(|k| saved.contains(k) && !in_use.contains(k));
        Ok(used)
    }

    /// Forgets the isolation choices of worktrees deleted outside worki. A missing parent folder
    /// means a drive that isn't mounted, say, so those stay.
    fn forget_missing_worktrees(&self) -> Result<()> {
        let projects = self.list_projects()?;
        let mut choices = self.worktree_choices()?;
        let before = choices.len();
        choices.retain(|path, _| {
            let path = Path::new(path);
            let kept = projects
                .iter()
                .any(|p| p.repo_path == path || (p.remote.is_some() && p.contains(path)));
            kept || path.exists() || !path.parent().is_some_and(Path::exists)
        });
        if choices.len() != before {
            self.save_worktree_choices(&choices)?;
        }
        Ok(())
    }

    fn snapshot_keys(&self, setting: &str) -> Result<Vec<SnapshotKey>> {
        let keys: Vec<SnapshotKey> = self.setting(setting)?;
        Ok(keys
            .into_iter()
            .map(|(engine, name)| (engine, worki_isolation::short_image_name(&name)))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn docker(image: &str) -> Isolation {
        Isolation::Docker {
            image: image.into(),
        }
    }

    fn key(name: &str) -> SnapshotKey {
        (SnapshotEngine::Docker, name.into())
    }

    fn start_from(svc: &ProjectService, default: Isolation) {
        let settings = IsolationSettings {
            default,
            ..Default::default()
        };
        svc.save_isolation_settings(&settings).unwrap();
    }

    fn service() -> ProjectService {
        ProjectService::new(Store::in_memory().unwrap())
    }

    #[test]
    fn a_snapshot_is_abandoned_once_nothing_starts_from_it_anymore() {
        let svc = service();
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        start_from(&svc, docker("worki-app:1"));
        assert!(svc.note_snapshot_use().unwrap().is_empty());

        start_from(&svc, Isolation::None);
        assert_eq!(svc.note_snapshot_use().unwrap(), [key("worki-app:1")]);
        assert_eq!(svc.note_snapshot_use().unwrap(), [key("worki-app:1")]);

        start_from(&svc, docker("worki-app:1"));
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    #[test]
    fn a_snapshot_never_used_stays() {
        let svc = service();
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    #[test]
    fn a_snapshot_saved_again_counts_as_never_used() {
        let svc = service();
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        start_from(&svc, docker("worki-app:1"));
        svc.note_snapshot_use().unwrap();
        start_from(&svc, Isolation::None);
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    #[test]
    fn an_image_worki_did_not_save_stays() {
        let svc = service();
        start_from(&svc, docker("worki-mine:1"));
        svc.note_snapshot_use().unwrap();
        start_from(&svc, Isolation::None);
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    #[test]
    fn a_snapshot_is_the_same_under_its_short_and_full_name() {
        let svc = service();
        svc.record_snapshot(&docker("app")).unwrap();
        start_from(&svc, docker("app"));
        svc.note_snapshot_use().unwrap();
        start_from(&svc, docker("docker.io/library/app:latest"));
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    fn project(svc: &ProjectService, dir: &Path) -> Project {
        let project = Project {
            id: "p".into(),
            name: "app".into(),
            repo_path: dir.join("app"),
            kind: ProjectKind::Git,
            worktree_root: dir.join("worktrees"),
            default_base: "main".into(),
            isolation: ProjectIsolation::Inherit,
            setup_script: None,
            remote: None,
        };
        svc.store.insert_project(&project).unwrap();
        project
    }

    #[test]
    fn a_worktree_deleted_outside_worki_uses_no_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let svc = service();
        let worktree = project(&svc, tmp.path()).worktree_root.join("w");
        std::fs::create_dir_all(&worktree).unwrap();
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        let choice = ProjectIsolation::Docker {
            image: "worki-app:1".into(),
        };
        svc.set_worktree_choice(&worktree, choice).unwrap();
        assert!(svc.note_snapshot_use().unwrap().is_empty());

        let away = tmp.path().join("unmounted");
        std::fs::rename(tmp.path().join("worktrees"), &away).unwrap();
        assert!(svc.note_snapshot_use().unwrap().is_empty());
        std::fs::rename(&away, tmp.path().join("worktrees")).unwrap();

        std::fs::remove_dir(&worktree).unwrap();
        assert_eq!(svc.note_snapshot_use().unwrap(), [key("worki-app:1")]);
    }

    #[test]
    fn a_worktree_outside_the_project_folders_still_uses_its_snapshot() {
        let tmp = tempfile::tempdir().unwrap();
        let svc = service();
        let project = project(&svc, tmp.path());
        let worktree = project.worktree_root.join("w");
        std::fs::create_dir_all(&worktree).unwrap();
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        let choice = ProjectIsolation::Docker {
            image: "worki-app:1".into(),
        };
        svc.set_worktree_choice(&worktree, choice).unwrap();
        svc.note_snapshot_use().unwrap();

        let patch = ProjectPatch {
            worktree_root: Some(tmp.path().join("elsewhere")),
            ..Default::default()
        };
        svc.update_project(&project.id, patch).unwrap();
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }

    #[test]
    fn a_job_uses_the_snapshot_its_worktrees_start_from() {
        let tmp = tempfile::tempdir().unwrap();
        let svc = service();
        project(&svc, tmp.path());
        svc.record_snapshot(&docker("worki-app:1")).unwrap();
        start_from(&svc, docker("worki-app:1"));
        let spec = serde_json::from_value(serde_json::json!({
            "name": "nightly",
            "prompt": "p",
            "profileId": "claude",
            "schedule": { "kind": "interval", "minutes": 60 },
            "place": { "kind": "fresh", "base": null },
            "isolation": { "kind": "docker", "image": "worki-app:1" },
        }))
        .unwrap();
        svc.save_job_group(None, &["p".into()], spec, true).unwrap();
        svc.note_snapshot_use().unwrap();
        start_from(&svc, Isolation::None);
        assert!(svc.note_snapshot_use().unwrap().is_empty());
    }
}
